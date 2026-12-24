//! `motion.simulate_study`: a run of `motion.simulate` kept as a motion study.
//!
//! A study drives joint values, and closed loops and motion links follow. Keying every joint of a
//! loop asks the loop solver for values it finds itself, so only the values the others follow from
//! are keyed: every joint outside a loop, and in loops one joint after another until the study
//! gives the simulation's positions. Links' followers are never keyed.

use std::collections::BTreeMap;

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_doc::joints;
use solidcraft_doc::motion::{MotionStudy, StudyKey};

use super::{Mapping, finite_positive, model_of};
use crate::cmd::CommandSpec;
use crate::cmd::motion::{drive_with_contact, keyed, study, values_at};
use crate::params::bad;
use crate::schema::motion_simulate::SimulateResult;
use crate::schema::motion_simulate_study::{SimulateStudyParams, SimulatedStudy};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const CMD: &str = "motion.simulate_study";
const CONTRACT: TypedContract<SimulateStudyParams> = TypedContract::new();

/// Steps of a study for each second, when not given.
const FPS: f64 = 24.0;
/// Most steps of a study made here (a key holds 10000 points).
const MAX_STEPS: f64 = 9999.0;
/// A value that changes by no more than this (degrees or mm) stands still.
const STILL: f64 = 1e-4;
/// How far a study may be from the simulation, degrees or mm.
const TOLERANCE: f64 = 0.1;
/// Most steps compared with the simulation each time a joint of a loop is keyed.
const COMPARED: usize = 120;

pub(crate) static COMMANDS: &[CommandSpec] = &[CommandSpec::new(CMD, "Simulate with Gravity", crate::checked!("motion.simulate_study", run))
    .at("SOLID", "ASSEMBLE")
    .icon("play")
    .enabled(super::enabled)
    .contract(&CONTRACT)
    .output(output_schema_for::<SimulatedStudy>)
    .params(
        "duration: s (> 0); name?; fps?: steps of the study for each second, 1…240 (default 24: real time in the Motion Study window; at most 9999 steps in all); \
         gravity?: [x,y,z] mm/s² (default [0,0,-9806.65]); drives?, forces?, use_joint_dynamics?: as motion.simulate takes them \
         → study, name, steps, keys (the joint values keyed: closed loops and motion links follow them), max_difference (deg or mm, from the simulation), warnings? \
         - simulates the assembly from where it is, at rest, and keeps the motion as a motion study for motion.play and motion.export_animation; \
         refused when nothing moves",
    )];

/// A joint value over the run.
struct Track {
    joint: u64,
    index: usize,
    angle: bool,
    /// Degrees or mm, one for each step.
    points: Vec<f64>,
    /// How much it changes over the run.
    range: f64,
    /// Whether the joint is part of a closed loop.
    in_loop: bool,
    /// Whether the joint holds a part to the ground.
    grounded: bool,
    /// Whether a motion link gives the value.
    follows: bool,
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let params: SimulateStudyParams = serde_json::from_value(p.clone()).map_err(|e| bad(CMD, e.to_string()))?;
    let duration = finite_positive("duration", params.duration)?;
    let fps = params.fps.unwrap_or(FPS);
    if !(1.0..=240.0).contains(&fps) {
        return Err(bad(CMD, "`fps` must be 1…240"));
    }
    let steps = (duration * fps).round().max(1.0);
    if steps > MAX_STEPS {
        return Err(bad(CMD, format!("the study would have more than {MAX_STEPS} steps: take a shorter duration or fewer fps")));
    }
    let interval = duration / steps;
    let mut inputs = p.as_object().cloned().unwrap_or_default();
    inputs.remove("name");
    inputs.remove("fps");
    inputs.insert("output_interval".into(), json!(interval));
    let result: SimulateResult =
        serde_json::from_value(super::run(s, &Value::Object(inputs))?).map_err(|e| EngineError::Other(format!("{CMD}: {e}")))?;
    let (_, map) = model_of(s, Vec3::ZERO)?;
    let tracks = tracks(s, &map, &result, interval);
    if !tracks.iter().any(|t| t.range > STILL) {
        return Err(bad(
            CMD,
            "nothing moves in this run: the parts are at rest where they are. Drive a joint to another position first, or choose another gravity direction",
        ));
    }
    let last = tracks.iter().map(|t| t.points.len()).max().unwrap_or(1).saturating_sub(1).max(1);
    let (keys, difference) = driving(s, &tracks, last)?;
    let mut request = json!({
        "steps": last,
        "keys": keys.iter().filter_map(|i| tracks.get(*i)).map(|t| json!({
            "joint": t.joint, "index": t.index, "points": t.points.iter().enumerate().collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    });
    if let (Some(name), Some(o)) = (&params.name, request.as_object_mut()) {
        o.insert("name".into(), json!(name));
    }
    let saved = study(s, &request)?;
    let text = |key: &str| saved.get(key).cloned().unwrap_or_default();
    let mut warnings = result.warnings;
    if let Ok(more) = serde_json::from_value::<Vec<String>>(text("warnings")) {
        warnings.extend(more);
    }
    if difference > TOLERANCE {
        warnings.push(format!(
            "the study is up to {difference:.2} (degrees or mm) from the simulation: a closed loop of the mechanism can go two ways from a position it passes"
        ));
    }
    let out = SimulatedStudy {
        study: text("study").as_u64().ok_or_else(|| EngineError::Other(format!("{CMD}: the study was not made")))?,
        name: text("name").as_str().unwrap_or_default().to_string(),
        steps: u32::try_from(last).unwrap_or(u32::MAX),
        keys: keys.len(),
        max_difference: difference,
        warnings,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(out).map_err(|e| EngineError::Other(e.to_string()))
}

/// The simulated joint values, one point for each step.
fn tracks(s: &Session, map: &Mapping, result: &SimulateResult, interval: f64) -> Vec<Track> {
    // The run can end with a sample a rounding away from the one before.
    let mut samples = Vec::with_capacity(result.samples.len());
    for sample in &result.samples {
        if (sample.time / interval).round() >= samples.len() as f64 {
            samples.push(sample);
        }
    }
    let ends = ends(s, map);
    let mut out = Vec::new();
    for (at, (joint, kind)) in map.joints.iter().enumerate() {
        for index in 0..kind.dofs().len() {
            let points: Vec<f64> = samples.iter().filter_map(|x| x.joints.get(at)?.values.get(index).copied()).collect();
            let (lo, hi) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
            out.push(Track {
                joint: *joint,
                index,
                angle: kind.is_angle(index),
                range: if points.is_empty() { 0.0 } else { hi - lo },
                points,
                in_loop: closes(&ends, *joint),
                grounded: ends.get(joint).is_some_and(|(a, b)| a.is_none() || b.is_none()),
                follows: map.link_followers.contains(&(*joint, index)),
            });
        }
    }
    out
}

/// The rigid groups each simulated joint holds together (`None`: the ground).
type Ends = BTreeMap<u64, (Option<usize>, Option<usize>)>;

fn ends(s: &Session, map: &Mapping) -> Ends {
    let doc = s.doc.active_assembly();
    let group = |occurrence: u64| map.group_of.get(&occurrence).copied().filter(|g| map.bodies.contains_key(g));
    let simulated = |id: u64| map.joints.iter().any(|(j, _)| *j == id);
    doc.assembly.joints.iter().filter(|j| simulated(j.id)).map(|j| (j.id, (group(j.a.occurrence), group(j.b.occurrence)))).collect()
}

/// Whether the two sides of `joint` still hang together without it.
fn closes(ends: &Ends, joint: u64) -> bool {
    let Some((from, to)) = ends.get(&joint) else { return false };
    let mut reached = vec![*from];
    let mut next = 0;
    while let Some(at) = reached.get(next).copied() {
        next += 1;
        for (_, (a, b)) in ends.iter().filter(|(id, _)| **id != joint) {
            for (one, other) in [(a, b), (b, a)] {
                if *one == at && !reached.contains(other) {
                    reached.push(*other);
                }
            }
        }
    }
    reached.contains(to)
}

/// The tracks to key, and how far the study then is from the simulation.
fn driving(s: &Session, tracks: &[Track], last: usize) -> Result<(Vec<usize>, f64)> {
    let moves = |t: &Track| t.range > STILL && !t.follows;
    let mut keys: Vec<usize> = tracks.iter().enumerate().filter(|(_, t)| moves(t) && !t.in_loop).map(|(i, _)| i).collect();
    // In a loop, the joint that turns the furthest at the ground first: a crank gives its slider's
    // position everywhere, a slider does not give its crank's at the ends of its stroke.
    let mut candidates: Vec<(usize, &Track)> = tracks.iter().enumerate().filter(|(_, t)| moves(t) && t.in_loop).collect();
    candidates.sort_by(|(_, a), (_, b)| {
        (!a.grounded, !a.angle).cmp(&(!b.grounded, !b.angle)).then(b.range.total_cmp(&a.range)).then((a.joint, a.index).cmp(&(b.joint, b.index)))
    });
    let mut best: Option<(Vec<usize>, f64)> = None;
    loop {
        let apart = if keys.is_empty() { tracks.iter().map(|t| t.range).collect() } else { differences(s, tracks, &keys, last) };
        let worst = apart.iter().copied().fold(0.0, f64::max);
        if !keys.is_empty() && best.as_ref().is_none_or(|(_, b)| worst < *b) {
            best = Some((keys.clone(), worst));
        }
        if worst <= TOLERANCE {
            break;
        }
        let next = candidates.iter().map(|(i, _)| *i).find(|i| !keys.contains(i) && apart.get(*i).is_some_and(|d| *d > TOLERANCE));
        let Some(next) = next else { break };
        keys.push(next);
    }
    let (keys, worst) = best.ok_or_else(|| bad(CMD, "no joint value to key moves in this run"))?;
    if !worst.is_finite() {
        return Err(bad(CMD, "the joints can't follow the simulated motion"));
    }
    Ok((keys, worst))
}

/// How far each track is at most from the study that keys `keys`, played on a copy; infinite where
/// the joints can't follow it.
fn differences(s: &Session, tracks: &[Track], keys: &[usize], last: usize) -> Vec<f64> {
    let study = MotionStudy {
        id: 0,
        name: "simulation".into(),
        steps: u32::try_from(last).unwrap_or(u32::MAX),
        keys: keys
            .iter()
            .filter_map(|i| tracks.get(*i))
            .map(|t| StudyKey {
                joint: t.joint,
                index: t.index,
                points: t.points.iter().enumerate().map(|(i, v)| (i as f64, if t.angle { v.to_radians() } else { *v })).collect(),
                exprs: Vec::new(),
                easings: Vec::new(),
                curves: Vec::new(),
            })
            .collect(),
        configs: Vec::new(),
        params: Vec::new(),
    };
    let given = keyed(&study);
    let mut copy = s.scratch();
    // The simulation does not read contacts, so they say nothing about which joints to key.
    copy.doc_mut().assembly.contact_enabled = false;
    let mut apart = vec![0.0_f64; tracks.len()];
    let compared = last.clamp(1, COMPARED);
    for k in 0..=compared {
        let step = k * last / compared;
        let placed = values_at(&copy, &study, step as f64, CMD).and_then(|want| drive_with_contact(&mut copy, &want, &given));
        if placed.is_err() {
            return vec![f64::INFINITY; tracks.len()];
        }
        let now = joints::joint_values(&copy.doc.active_assembly().assembly);
        for (far, t) in apart.iter_mut().zip(tracks) {
            let (Some(at), Some(want)) = (now.get(&t.joint).and_then(|q| q.get(t.index)), t.points.get(step)) else { continue };
            let off = if t.angle {
                let off = (at.to_degrees() - want).rem_euclid(360.0);
                off.min(360.0 - off)
            } else {
                (at - want).abs()
            };
            *far = far.max(off);
        }
    }
    apart
}
