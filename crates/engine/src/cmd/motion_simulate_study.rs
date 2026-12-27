//! `motion.simulate_study`: a run of `motion.simulate` kept as a motion study.
//!
//! A study drives joint values, and closed loops and motion links follow. Keying every joint of a
//! loop asks the loop solver for values it finds itself, so only the values the others follow from
//! are keyed: every joint outside a loop, and in loops one joint after another until the study
//! gives the simulation's positions. Links' followers are never keyed.
//!
//! No joint value says where a part is that nothing holds to the ground: with `contact` the study
//! keeps where such parts go themselves (`LooseMotion`).

use std::collections::{BTreeMap, BTreeSet};

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_doc::joints;
use solidcraft_doc::motion::{LooseFrame, LooseMotion, LoosePart, MotionStudy, StudyKey};
use solidcraft_doc::{is_placement, mat_inverse, mat_mul};
use solidcraft_geom::Vec3Geom;

use super::{Mapping, finite_positive, model_of};
use crate::cmd::CommandSpec;
use crate::cmd::motion::{drive_with_contact, keyed, study, values_at};
use crate::params::bad;
use crate::schema::motion_simulate::{SimulateResult, SimulatedContact, SimulationSample};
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
         gravity?: [x,y,z] mm/s² (default [0,0,-9806.65]); drives?, forces?, use_joint_dynamics?, contact?, bounce?, friction?: as motion.simulate takes them; with contact the study also keeps where the parts go that no joint holds to the ground \
         → study, name, steps, keys (the joint values keyed: closed loops and motion links follow them), loose_parts? (parts kept that way), contact? (as motion.simulate's), max_difference (deg or mm, from the simulation), warnings? \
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
    let samples = by_step(&result, interval);
    let ends = ends(s, &map);
    let loose_groups = if params.contact.unwrap_or(false) { loose_groups(&map, &ends) } else { BTreeSet::new() };
    let is_loose = |t: &Track| ends.get(&t.joint).is_some_and(|(a, b)| [a, b].into_iter().flatten().any(|g| loose_groups.contains(g)));
    let (apart, tracks): (Vec<Track>, Vec<Track>) = tracks(&map, &ends, &samples).into_iter().partition(is_loose);
    let loose = LooseMotion {
        parts: loose_parts(s, &map, &loose_groups, &samples)?,
        values: apart.iter().filter(|t| t.range > STILL).map(Track::key).collect(),
    };
    if loose.is_empty() && !tracks.iter().any(|t| t.range > STILL) {
        return Err(bad(
            CMD,
            "nothing moves in this run: the parts are at rest where they are. Drive a joint to another position first, choose another gravity direction, or lower the friction",
        ));
    }
    let last = samples.len().saturating_sub(1).max(1);
    let (keys, difference) = if !loose.is_empty() && !tracks.iter().any(Track::drives) { (Vec::new(), 0.0) } else { driving(s, &tracks, last)? };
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
    let made = text("study").as_u64().ok_or_else(|| EngineError::Other(format!("{CMD}: the study was not made")))?;
    let mut warnings = result.warnings;
    warnings.extend(falling(s, &map, &loose_groups, &loose, &result.contact));
    let loose_parts = loose.parts.len();
    if !loose.is_empty()
        && let Some(m) = s.doc_mut().assembly.studies.iter_mut().find(|m| m.id == made)
    {
        m.loose = loose;
    }
    if let Ok(more) = serde_json::from_value::<Vec<String>>(text("warnings")) {
        warnings.extend(more);
    }
    if difference > TOLERANCE {
        warnings.push(format!(
            "the study is up to {difference:.2} (degrees or mm) from the simulation: a closed loop of the mechanism can go two ways from a position it passes"
        ));
    }
    let out = SimulatedStudy {
        study: made,
        name: text("name").as_str().unwrap_or_default().to_string(),
        steps: u32::try_from(last).unwrap_or(u32::MAX),
        keys: keys.len(),
        loose_parts,
        contact: result.contact,
        max_difference: difference,
        warnings,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(out).map_err(|e| EngineError::Other(e.to_string()))
}

impl Track {
    /// Whether the study can key it: it moves, and no motion link gives it.
    fn drives(&self) -> bool {
        self.range > STILL && !self.follows
    }

    /// As a study keeps it (radians and mm).
    fn key(&self) -> StudyKey {
        StudyKey {
            joint: self.joint,
            index: self.index,
            points: self.points.iter().enumerate().map(|(i, v)| (i as f64, if self.angle { v.to_radians() } else { *v })).collect(),
            exprs: Vec::new(),
            easings: Vec::new(),
            curves: Vec::new(),
        }
    }
}

/// The run's samples, one for each step.
fn by_step(result: &SimulateResult, interval: f64) -> Vec<&SimulationSample> {
    // The run can end with a sample a rounding away from the one before.
    let mut samples = Vec::with_capacity(result.samples.len());
    for sample in &result.samples {
        if (sample.time / interval).round() >= samples.len() as f64 {
            samples.push(sample);
        }
    }
    samples
}

/// The simulated joint values, one point for each step.
fn tracks(map: &Mapping, ends: &Ends, samples: &[&SimulationSample]) -> Vec<Track> {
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
                in_loop: closes(ends, *joint),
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

/// The moving groups that no chain of simulated joints holds to the ground.
fn loose_groups(map: &Mapping, ends: &Ends) -> BTreeSet<usize> {
    let mut beside: BTreeMap<Option<usize>, Vec<Option<usize>>> = BTreeMap::new();
    for (a, b) in ends.values() {
        beside.entry(*a).or_default().push(*b);
        beside.entry(*b).or_default().push(*a);
    }
    let mut held = BTreeSet::from([None]);
    let mut next = vec![None];
    while let Some(at) = next.pop() {
        for other in beside.get(&at).into_iter().flatten() {
            if held.insert(*other) {
                next.push(*other);
            }
        }
    }
    map.bodies.keys().copied().filter(|g| !held.contains(&Some(*g))).collect()
}

/// Where the parts of the loose groups that move go, by step.
fn loose_parts(s: &Session, map: &Mapping, groups: &BTreeSet<usize>, samples: &[&SimulationSample]) -> Result<Vec<LoosePart>> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    // Where the parts are shown, as the run started from.
    let mut doc = s.doc.active_assembly().into_owned();
    for o in &mut doc.occurrences {
        if let Some(m) = s.pending_moves.get(&o.id) {
            o.transform = *m;
        }
    }
    let unplaced = || EngineError::Other(format!("{CMD}: a part has no placement"));
    let mut out = Vec::new();
    let mut total = 0_usize;
    for group in groups {
        let Some(body) = map.bodies.get(group) else { continue };
        let frames = frames(samples, *group);
        if frames.len() < 2 {
            continue;
        }
        let start = LooseFrame { step: 0.0, origin: body.center - body.axes.mul_vec(body.local_center), x: body.axes.col(0), z: body.axes.col(2) };
        let back = start.mat().and_then(|m| mat_inverse(&m)).ok_or_else(unplaced)?;
        let members: Vec<_> = doc.occurrences.iter().filter(|o| map.group_of.get(&o.id) == Some(group)).collect();
        let components: BTreeSet<u64> = members.iter().map(|o| o.component).collect();
        // A part inside another of the group goes with it.
        for o in members.iter().filter(|o| !components.contains(&o.parent)) {
            total = total.saturating_add(frames.len());
            if total > LooseMotion::MAX_FRAMES {
                return Err(bad(
                    CMD,
                    "too many loose parts for a study this long: take a shorter duration, fewer fps, or ground the parts that need not move",
                ));
            }
            let place = mat_mul(&back, &joints::occurrence_world(&doc, o.id));
            if !is_placement(&place) {
                return Err(unplaced());
            }
            out.push(LoosePart { occurrence: o.id, place, frames: frames.clone() });
        }
    }
    let parent: BTreeMap<u64, u64> = doc.occurrences.iter().map(|o| (o.id, o.parent)).collect();
    out.sort_by_cached_key(|p| parent.get(&p.occurrence).map_or(0, |c| doc.first_path(*c).len()));
    Ok(out)
}

/// A group's frames by step, without those between two like them; one when it stands still.
fn frames(samples: &[&SimulationSample], group: usize) -> Vec<LooseFrame> {
    // A millionth of a mm, and as much of a turn, is all a file needs.
    let round = |v: [f64; 3], to: f64| {
        let [x, y, z] = v.map(|x| (x * to).round() / to);
        Vec3::new(x, y, z)
    };
    let all: Vec<LooseFrame> = samples
        .iter()
        .enumerate()
        .filter_map(|(step, sample)| {
            let g = sample.groups.iter().find(|g| g.group == group)?;
            Some(LooseFrame { step: step as f64, origin: round(g.origin, 1e6), x: round(g.x, 1e9), z: round(g.z, 1e9) })
        })
        .collect();
    let like = |a: &LooseFrame, b: &LooseFrame| a.origin.dist(b.origin) < STILL && a.x.dist(b.x) < STILL * 1e-2 && a.z.dist(b.z) < STILL * 1e-2;
    let mut out: Vec<LooseFrame> = Vec::new();
    for (i, frame) in all.iter().enumerate() {
        let as_last = out.last().is_some_and(|last| like(last, frame));
        // The last of a stretch at rest stays: the way on starts there, not where the rest did.
        let as_next = all.get(i + 1).is_none_or(|next| like(frame, next));
        if !(as_last && as_next) {
            out.push(*frame);
        }
    }
    out
}

/// What to say about the loose parts that meet nothing on their way.
fn falling(s: &Session, map: &Mapping, groups: &BTreeSet<usize>, loose: &LooseMotion, met: &Option<SimulatedContact>) -> Option<String> {
    let touched: BTreeSet<usize> = met
        .iter()
        .flat_map(|c| &c.touches)
        .flat_map(|t| [t.a.occurrence, t.b.occurrence])
        .filter_map(|o| map.group_of.get(&o).copied())
        .filter(|g| groups.contains(g))
        .collect();
    let names: Vec<String> = loose
        .parts
        .iter()
        .filter(|p| map.group_of.get(&p.occurrence).is_some_and(|g| !touched.contains(g)))
        .filter_map(|p| s.doc.occurrences.iter().find(|o| o.id == p.occurrence))
        .map(|o| format!("`{}`", o.name))
        .collect();
    let more = names.len().saturating_sub(3);
    let listed = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    (!names.is_empty()).then(|| format!("no joint holds {listed}{more} and nothing stops them in this run: ground a part under them, or join them"))
}

/// The tracks to key, and how far the study then is from the simulation.
fn driving(s: &Session, tracks: &[Track], last: usize) -> Result<(Vec<usize>, f64)> {
    let moves = Track::drives;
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
        keys: keys.iter().filter_map(|i| tracks.get(*i)).map(Track::key).collect(),
        configs: Vec::new(),
        params: Vec::new(),
        loose: Default::default(),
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
