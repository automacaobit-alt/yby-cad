//! Keeping shapes that meet apart (see `contact.rs`): one-sided equations beside the joints'.
//!
//! After a step the bodies are first moved the least (mass-weighted) that takes every shape out of
//! the others, then the velocities the contacts don't allow are taken out, as the joints'
//! projections do for `Φ = 0`. A contact only pushes, so with the joint equations `E`, the
//! contacts `C` and `S = J M⁻¹ Jᵀ`, the pushes `λ` solve
//!
//! ```text
//! E:  S λ + b = 0,      C:  S λ + b ≥ 0,  λ ≥ 0,  λ·(S λ + b) = 0
//! ```
//!
//! The joints' part is eliminated exactly, and what is left for the contacts is solved by projected
//! Gauss–Seidel, which takes contacts that repeat each other. A joint value at its limit is held
//! there the same way, so a push does not move it past.
//!
//! A bounce asks more of a contact the shapes come together at: that they leave it with a share of
//! the speed they met with. Friction adds two equations along each contact, whose push `λ_t` stops
//! the sliding as far as `|λ_t| ≤ μ λ` lets it.

use super::{Kin, PsdFactor, Row, STRIDE, Sym, System, put_quat, put3, quat, stop_band, v3};
use crate::contact::{Feature, Pose, Touch};
use crate::math::Quat;
use crate::model::MAX_MAGNITUDE;
use crate::system::RANK_TOL;
use crate::{DynamicsError, Result};
use solidcraft_geom::Vec3Geom;
use solidcraft_kernel_api::Vec3;
use std::collections::{BTreeMap, BTreeSet};

/// Shapes within this (mm) of each other after the push touch: their speeds are matched.
const TOUCHING: f64 = 1e-3;
/// Shapes are pushed until none is further than this (mm) inside another.
const APART: f64 = 1e-5;
/// Shapes that turn as they are pushed apart end this share of how far they were in each other from
/// touching, at most, and count as touching: their speeds would go on growing otherwise, as every
/// step pushes them the same way again.
const OVERSHOT: f64 = 0.25;
/// Shapes this near (mm) are kept from meeting while others are pushed.
const NEAR: f64 = 0.05;
/// Rounds of measuring and pushing in one step.
const MAX_ROUNDS: usize = 12;
const MAX_SWEEPS: usize = 400;
/// Shapes that come together slower than this (mm/s) don't bounce: they rest.
const BOUNCES: f64 = 10.0;
/// More kinetic energy after a blow than before it, as a share, is not rounding.
const GAINED: f64 = 1e-6;

/// What touched at a step's end: the pair, and how fast its shapes came together (mm/s).
pub(crate) type Met = Vec<(usize, f64)>;

/// How far each touch was passed into in a step (mm).
pub(crate) type Depths = BTreeMap<(usize, Feature), f64>;

/// The touches with the bodies somewhere, up to a distance (mm).
pub(crate) type Find<'a> = &'a dyn Fn(&[Pose], f64) -> Vec<Touch>;

/// What changes in the bodies' motions: (linear, angular) for each.
type Changes = Vec<(Vec3, Vec3)>;

/// How much of a push goes along the shapes: the last rows are two for each of the first
/// `touches` one-sided ones, and their push is at most `friction` times that one's.
#[derive(Clone, Copy)]
struct Grip {
    touches: usize,
    friction: f64,
}

/// A step that ends with shapes touching: where it started, and how long it was (s).
#[derive(Clone, Copy)]
pub(crate) struct Stepped<'a> {
    pub(crate) from: &'a [f64],
    pub(crate) h: f64,
}

/// How shapes that touch act on each other besides keeping apart.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Surface {
    /// The share of the speed they meet with that they part with.
    pub(crate) bounce: f64,
    pub(crate) friction: f64,
}

/// The equation of a touch: `phi` is the gap, `J u` how fast it opens.
fn touch_row(kin: &[Kin], t: &Touch) -> Row {
    row_along(kin, t, t.normal, t.gap)
}

/// `J u` is how fast A's shape moves from B's along `way` where they touch.
fn row_along(kin: &[Kin], t: &Touch, way: Vec3, phi: f64) -> Row {
    let side = |body: Option<usize>, n: Vec3| {
        let b = body?;
        let r = t.point - kin.get(b)?.x;
        Some((b, n, r.cross(n)))
    };
    Row::new(side(t.a, way), side(t.b, -way), phi, 0.0)
}

fn turned(row: Row) -> Row {
    let back = |b: Option<(usize, Vec3, Vec3)>| b.map(|(i, l, a)| (i, -l, -a));
    Row { a: back(row.a), b: back(row.b), c: back(row.c), d: back(row.d), phi: -row.phi, jdot_u: -row.jdot_u, rate_target: -row.rate_target }
}

impl System {
    pub(crate) fn poses(&self, y: &[f64]) -> Vec<Pose> {
        self.kinematics(y).iter().map(|k| Pose { x: k.x, rot: k.rot }).collect()
    }

    /// The energy the bodies and springs hold (µJ).
    pub(crate) fn held_energy(&self, y: &[f64]) -> f64 {
        let e = self.energy(y);
        e.kinetic + e.gravity + e.spring
    }

    pub(crate) fn has_drives(&self) -> bool {
        !self.drives.is_empty()
    }

    /// How long the drives have waited (s).
    pub(crate) fn waited(&self) -> f64 {
        self.waited.get()
    }

    /// Sets how long the drives have waited, and whether they stand still now.
    pub(crate) fn wait(&self, waited: f64, still: bool) {
        self.waited.set(waited);
        self.still.set(still);
    }

    /// The equations that hold both ways: the joints', the drives' and the links'.
    fn held_rows(&self, kin: &[Kin], t: f64, y: &[f64]) -> Vec<Row> {
        let mut rows = self.rows(kin, t, y);
        // `rows` puts the stops whose value is past its limit last.
        let past = self
            .stops
            .iter()
            .filter(|&&(i, lo, hi)| {
                let phi = self.coord_row(kin, y, i).phi;
                let (eps_lo, eps_hi) = stop_band(lo, hi);
                phi > hi + eps_hi || phi < lo - eps_lo
            })
            .count();
        rows.truncate(rows.len().saturating_sub(past));
        rows
    }

    /// The room each joint value has to its limits, as one-sided equations.
    fn limit_rows(&self, kin: &[Kin], y: &[f64]) -> Vec<Row> {
        let mut out = Vec::new();
        for &(i, lo, hi) in &self.stops {
            let mut upper = turned(self.coord_row(kin, y, i));
            upper.phi += hi;
            let mut lower = self.coord_row(kin, y, i);
            lower.phi -= lo;
            out.extend([upper, lower]);
        }
        out
    }

    /// The least change of the bodies' motions (linear, angular) that makes the first `held`
    /// rows' `b` zero and none of the others' negative; and with a `grip`, how much of the change
    /// its friction made.
    fn push(&self, kin: &[Kin], rows: &[Row], b: &[f64], held: usize, grip: Option<Grip>) -> Result<(Changes, Option<Changes>)> {
        let failed = || DynamicsError::Singular { time: f64::NAN };
        let (s, w) = self.schur(kin, rows);
        let n = rows.len();
        let sided = n.saturating_sub(held);
        let b_at = |i: usize| b.get(i).copied().unwrap_or(0.0);
        // The joints' answer to each one-sided push, and to their own `b`.
        let mut answers: Vec<Vec<f64>> = vec![Vec::new(); sided];
        let mut own = Vec::new();
        if held > 0 {
            let mut e = Sym::zeros(held);
            for r in 0..held {
                for c in 0..held {
                    e.set(r, c, s.get(r, c));
                }
            }
            let factor = PsdFactor::new(e, RANK_TOL).ok_or_else(failed)?;
            own = factor.solve(b.get(..held).unwrap_or(&[])).ok_or_else(failed)?;
            for (k, answer) in answers.iter_mut().enumerate() {
                let column: Vec<f64> = (0..held).map(|r| s.get(r, held + k)).collect();
                *answer = factor.solve(&column).ok_or_else(failed)?;
            }
        }
        let through = |i: usize, answer: &[f64]| answer.iter().enumerate().map(|(r, z)| s.get(r, held + i) * z).sum::<f64>();
        let mut g = Sym::zeros(sided);
        for i in 0..sided {
            for (j, answer) in answers.iter().enumerate() {
                g.set(i, j, s.get(held + i, held + j) - through(i, answer));
            }
        }
        let q: Vec<f64> = (0..sided).map(|i| b_at(held + i) - through(i, &own)).collect();
        let size = q.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        // The pushes each one-sided equation feels: few of them, as most touches share no body.
        let felt: Vec<Vec<(usize, f64)>> = (0..sided).map(|i| (0..sided).map(|j| (j, g.get(i, j))).filter(|(_, x)| *x != 0.0).collect()).collect();
        let left = |on: &[f64], i: usize| -> f64 {
            let pushed: f64 = felt.get(i).into_iter().flatten().map(|(j, x)| x * on.get(*j).copied().unwrap_or(0.0)).sum();
            q.get(i).copied().unwrap_or(0.0) + pushed
        };
        // Nothing the joints leave free moves along an equation without this.
        let gives = |i: usize| Some(g.get(i, i)).filter(|d| *d > 1e-9 * s.get(held + i, held + i));
        let along = grip.map_or(0, |grip| 2 * grip.touches);
        let normals = sided.saturating_sub(along);
        let solve = |on: &mut [f64], grip: Option<Grip>| {
            for _ in 0..MAX_SWEEPS {
                let mut change = 0.0_f64;
                for i in 0..normals {
                    let Some(d) = gives(i) else { continue };
                    let rest = left(on, i);
                    if let Some(l) = on.get_mut(i) {
                        let new = (*l - rest / d).max(0.0);
                        change = change.max((new - *l).abs() * d);
                        *l = new;
                    }
                }
                for k in 0..grip.map_or(0, |grip| grip.touches) {
                    let at = [normals + 2 * k, normals + 2 * k + 1];
                    let most = grip.map_or(0.0, |grip| grip.friction) * on.get(k).copied().unwrap_or(0.0);
                    // No push along moves the shapes more than this: the pair's trace.
                    let d: f64 = at.iter().filter_map(|i| gives(*i)).sum();
                    if !(d > 0.0) {
                        continue;
                    }
                    let was = at.map(|i| on.get(i).copied().unwrap_or(0.0));
                    let rest = at.map(|i| if gives(i).is_some() { left(on, i) } else { 0.0 });
                    let mut new = [was[0] - rest[0] / d, was[1] - rest[1] / d];
                    let long = (new[0] * new[0] + new[1] * new[1]).sqrt();
                    if long > most {
                        new = new.map(|x| x * most / long);
                    }
                    for ((i, x), old) in at.into_iter().zip(new).zip(was) {
                        change = change.max((x - old).abs() * d);
                        if let Some(l) = on.get_mut(i) {
                            *l = x;
                        }
                    }
                }
                if !(change > 1e-12 + 1e-10 * size) {
                    break;
                }
            }
        };
        let moved = |on: &[f64]| {
            let mut lambda: Vec<f64> = own.iter().map(|v| -v).collect();
            for (answer, l) in answers.iter().zip(on) {
                for (x, z) in lambda.iter_mut().zip(answer) {
                    *x -= z * l;
                }
            }
            lambda.extend(on);
            let mut out: Changes = vec![(Vec3::ZERO, Vec3::ZERO); self.bodies.len()];
            for (wr, l) in w.iter().zip(&lambda) {
                for (i, ml, ma) in wr {
                    if let Some(o) = out.get_mut(*i) {
                        o.0 += *ml * *l;
                        o.1 += *ma * *l;
                    }
                }
            }
            out
        };
        let mut on = vec![0.0; sided];
        solve(&mut on, None);
        let smooth = moved(&on);
        if grip.is_none() {
            return Ok((smooth, None));
        }
        solve(&mut on, grip);
        let gripped = moved(&on);
        let by_friction = gripped.iter().zip(&smooth).map(|(g, s)| (g.0 - s.0, g.1 - s.1)).collect();
        Ok((gripped, Some(by_friction)))
    }

    /// Moves body `i` by `dx` and turns it by `turn` (a rotation vector).
    fn shift(y: &mut [f64], i: usize, dx: Vec3, turn: Vec3) -> Result<()> {
        let at = i * STRIDE;
        put3(y, at, v3(y, at) + dx);
        let q = Quat::from_rotation_vector(turn).compose(quat(y, at + 3)).normalized().ok_or(DynamicsError::Diverged { time: f64::NAN })?;
        put_quat(y, at + 3, q);
        Ok(())
    }

    /// Moves the bodies the least that takes the shapes out of each other, on the joints.
    /// Returns how far (mm) one is still inside another, and how far each was.
    pub(crate) fn move_apart(&self, t: f64, y: &mut [f64], find: Find<'_>) -> Result<(f64, Depths)> {
        let mut left = 0.0;
        let mut depths = Depths::new();
        for round in 0..=MAX_ROUNDS {
            let kin = self.kinematics(y);
            let touches = find(&self.poses(y), NEAR);
            left = touches.iter().map(|t| -t.gap).fold(0.0, f64::max);
            for t in touches.iter().filter(|t| t.gap < 0.0) {
                let depth = depths.entry((t.pair, t.feature)).or_insert(0.0);
                *depth = depth.max(-t.gap);
            }
            if left <= APART || round == MAX_ROUNDS {
                break;
            }
            let mut rows = self.held_rows(&kin, t, y);
            let held = rows.len();
            rows.extend(touches.iter().map(|t| touch_row(&kin, t)));
            rows.extend(self.limit_rows(&kin, y));
            let b: Vec<f64> = rows.iter().map(|r| r.phi).collect();
            for (i, (dx, turn)) in self.push(&kin, &rows, &b, held, None)?.0.into_iter().enumerate() {
                Self::shift(y, i, dx, turn)?;
            }
            if !y.iter().all(|x| x.is_finite() && x.abs() < MAX_MAGNITUDE) {
                return Err(DynamicsError::Diverged { time: f64::NAN });
            }
        }
        Ok((left, depths))
    }

    /// Takes out the speeds with which shapes that touch, or were pushed apart from `depths`, go
    /// into each other, and returns what touched. Shapes that bounce part with a share of the speed
    /// they met with, and friction slows what slides.
    pub(crate) fn stop_at_touches(&self, t: f64, y: &mut [f64], depths: &Depths, find: Find<'_>, surface: Surface, step: Stepped<'_>) -> Result<Met> {
        let kin = self.kinematics(y);
        // The bodies where they are now, as fast as they were when the step began.
        let before: Vec<Kin> = kin.iter().zip(self.kinematics(step.from)).map(|(k, was)| Kin { v: was.v, w: was.w, ..*k }).collect();
        let within = depths.values().fold(TOUCHING, |m, d| m.max(OVERSHOT * d));
        let touches: Vec<Touch> = find(&self.poses(y), within)
            .into_iter()
            .filter(|t| t.gap <= depths.get(&(t.pair, t.feature)).map_or(TOUCHING, |d| TOUCHING.max(OVERSHOT * d)))
            .collect();
        if touches.is_empty() {
            return Ok(Met::new());
        }
        let mut rows = self.held_rows(&kin, t, y);
        let held = rows.len();
        let mut met = Met::new();
        // How fast each touch is to open after a bounce, and the bodies that landed in this step.
        let mut parts = Vec::with_capacity(touches.len());
        let mut landed = BTreeSet::new();
        for touch in &touches {
            let row = touch_row(&kin, touch);
            let speed = (-row.rate(&kin)).max(0.0);
            let came = -row.rate(&before);
            let mut part = 0.0;
            if came > BOUNCES && speed > BOUNCES {
                landed.extend([touch.a, touch.b].into_iter().flatten());
                // They met before the step's end, when the push that brought them this deep began.
                let depth = depths.get(&(touch.pair, touch.feature)).copied().unwrap_or(0.0);
                let since = (2.0 * depth / ((came + speed) * step.h)).clamp(0.0, 1.0);
                part = surface.bounce * (speed - (speed - came) * if since.is_finite() { since } else { 0.0 });
            }
            parts.push(part);
            match met.iter_mut().find(|(pair, _)| *pair == touch.pair) {
                Some((_, most)) => *most = most.max(speed),
                None => met.push((touch.pair, speed)),
            }
            rows.push(row);
        }
        // A value at its limit does not go on past it.
        rows.extend(self.limit_rows(&kin, y).into_iter().filter(|r| r.phi <= 1e-6));
        let grip = (surface.friction > 0.0).then_some(Grip { touches: touches.len(), friction: surface.friction });
        if grip.is_some() {
            for touch in &touches {
                let side = touch.normal.any_perp();
                rows.extend([side, touch.normal.cross(side)].map(|way| row_along(&kin, touch, way, 0.0)));
            }
        }
        let still: Vec<f64> = rows.iter().map(|r| r.rate(&kin) - r.rate_target).collect();
        let mut b = still.clone();
        for (x, part) in b.iter_mut().skip(held).zip(&parts) {
            *x -= part;
        }
        let bounces = parts.iter().any(|p| *p > 0.0);
        let speeds = |change: &Changes| -> Vec<f64> {
            let mut to = y.to_vec();
            for (i, (dv, dw)) in change.iter().enumerate() {
                let at = i * STRIDE;
                put3(&mut to, at + 7, v3(y, at + 7) + *dv);
                put3(&mut to, at + 10, v3(y, at + 10) + *dw);
            }
            to
        };
        let (change, mut by_friction) = self.push(&kin, &rows, &b, held, grip)?;
        let mut to = speeds(&change);
        // Friction and a bounce at once can ask for more than the bodies brought: they don't
        // bounce then. What a drive moves may well gain.
        if bounces && !self.has_drives() && self.energy(&to).kinetic > self.energy(y).kinetic * (1.0 + GAINED) {
            let (change, by) = self.push(&kin, &rows, &still, held, grip)?;
            to = speeds(&change);
            by_friction = by;
        }
        y.copy_from_slice(&to);
        // Friction held the bodies back all through the step, not at its end only: they are half
        // of what it did to their speeds times the step behind. Without this they would creep.
        for (i, (dv, dw)) in by_friction.into_iter().flatten().enumerate() {
            if !landed.contains(&i) {
                Self::shift(y, i, dv * (0.5 * step.h), dw * (0.5 * step.h))?;
            }
        }
        Ok(met)
    }
}
