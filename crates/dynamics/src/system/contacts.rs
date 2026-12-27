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

use super::{Kin, PsdFactor, Row, STRIDE, Sym, System, put_quat, put3, quat, stop_band, v3};
use crate::contact::{Feature, Pose, Touch};
use crate::math::Quat;
use crate::model::MAX_MAGNITUDE;
use crate::system::RANK_TOL;
use crate::{DynamicsError, Result};
use solidcraft_geom::Vec3Geom;
use solidcraft_kernel_api::Vec3;
use std::collections::BTreeMap;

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

/// What touched at a step's end: the pair, and how fast its shapes came together (mm/s).
pub(crate) type Met = Vec<(usize, f64)>;

/// How far each touch was passed into in a step (mm).
pub(crate) type Depths = BTreeMap<(usize, Feature), f64>;

/// The touches with the bodies somewhere, up to a distance (mm).
pub(crate) type Find<'a> = &'a dyn Fn(&[Pose], f64) -> Vec<Touch>;

/// The equation of a touch: `phi` is the gap, `J u` how fast it opens.
fn touch_row(kin: &[Kin], t: &Touch) -> Row {
    let side = |body: Option<usize>, n: Vec3| {
        let b = body?;
        let r = t.point - kin.get(b)?.x;
        Some((b, n, r.cross(n)))
    };
    Row::new(side(t.a, t.normal), side(t.b, -t.normal), t.gap, 0.0)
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
    /// rows' `b` zero and none of the others' negative.
    fn push(&self, kin: &[Kin], rows: &[Row], b: &[f64], held: usize) -> Result<Vec<(Vec3, Vec3)>> {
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
        let mut on = vec![0.0; sided];
        for _ in 0..MAX_SWEEPS {
            let mut change = 0.0_f64;
            for i in 0..sided {
                let d = g.get(i, i);
                // Nothing the joints leave free moves along it.
                if !(d > 1e-9 * s.get(held + i, held + i)) {
                    continue;
                }
                let left: f64 = q.get(i).copied().unwrap_or(0.0) + on.iter().enumerate().map(|(j, l)| g.get(i, j) * l).sum::<f64>();
                if let Some(l) = on.get_mut(i) {
                    let new = (*l - left / d).max(0.0);
                    change = change.max((new - *l).abs() * d);
                    *l = new;
                }
            }
            if !(change > 1e-12 + 1e-10 * size) {
                break;
            }
        }
        let mut lambda: Vec<f64> = own.iter().map(|v| -v).collect();
        for (answer, l) in answers.iter().zip(&on) {
            for (x, z) in lambda.iter_mut().zip(answer) {
                *x -= z * l;
            }
        }
        lambda.extend(on);
        let mut out = vec![(Vec3::ZERO, Vec3::ZERO); self.bodies.len()];
        for (wr, l) in w.iter().zip(&lambda) {
            for (i, ml, ma) in wr {
                if let Some(o) = out.get_mut(*i) {
                    o.0 += *ml * *l;
                    o.1 += *ma * *l;
                }
            }
        }
        Ok(out)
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
            for (i, (dx, turn)) in self.push(&kin, &rows, &b, held)?.into_iter().enumerate() {
                let at = i * STRIDE;
                put3(y, at, v3(y, at) + dx);
                let q = Quat::from_rotation_vector(turn).compose(quat(y, at + 3)).normalized().ok_or(DynamicsError::Diverged { time: f64::NAN })?;
                put_quat(y, at + 3, q);
            }
            if !y.iter().all(|x| x.is_finite() && x.abs() < MAX_MAGNITUDE) {
                return Err(DynamicsError::Diverged { time: f64::NAN });
            }
        }
        Ok((left, depths))
    }

    /// Takes out the speeds with which shapes that touch, or were pushed apart from `depths`, go
    /// into each other, and returns what touched.
    pub(crate) fn stop_at_touches(&self, t: f64, y: &mut [f64], depths: &Depths, find: Find<'_>) -> Result<Met> {
        let kin = self.kinematics(y);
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
        for touch in &touches {
            let row = touch_row(&kin, touch);
            let speed = (-row.rate(&kin)).max(0.0);
            match met.iter_mut().find(|(pair, _)| *pair == touch.pair) {
                Some((_, most)) => *most = most.max(speed),
                None => met.push((touch.pair, speed)),
            }
            rows.push(row);
        }
        // A value at its limit does not go on past it.
        rows.extend(self.limit_rows(&kin, y).into_iter().filter(|r| r.phi <= 1e-6));
        let b: Vec<f64> = rows.iter().map(|r| r.rate(&kin) - r.rate_target).collect();
        for (i, (dv, dw)) in self.push(&kin, &rows, &b, held)?.into_iter().enumerate() {
            let at = i * STRIDE;
            put3(y, at + 7, v3(y, at + 7) + dv);
            put3(y, at + 10, v3(y, at + 10) + dw);
        }
        Ok(met)
    }
}
