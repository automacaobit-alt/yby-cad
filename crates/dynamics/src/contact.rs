//! Which parts of two bodies meet: contact between closed triangle meshes ([`Contacts`]).
//!
//! Two meshes that were apart first meet where a corner of one reaches a face of the other or
//! where an edge of one crosses an edge of the other. [`Detector::near`] lists the corner–face and
//! edge–edge pairs close enough to meet during a step, at the step's start, where the meshes are
//! still apart; [`Near::touches`] then measures them at the step's end. Measuring the same features
//! at both ends tells which face was passed however deep the step went, and at what point.
//!
//! A gap is signed: along the face's outward normal, or along the common normal of two edges, taken
//! the way both edges' faces allow. What is done about a gap that has closed is in
//! `system/contacts.rs`.
//!
//! Curved faces count as the flat triangles that stand for them. Bodies that pass into each other at
//! the start are left out ([`Skipped`]): there is no side to push them to.

use std::cell::Cell;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use solidcraft_geom::{Aabb3, Bvh, Vec3Geom};
use solidcraft_kernel_api::Vec3;

use crate::math::Mat3;
use crate::model::MAX_MAGNITUDE;
use crate::{DynamicsError, Result};

/// Triangles all contact shapes may have together.
pub const MAX_CONTACT_TRIANGLES: usize = 500_000;
/// Pairs of shapes a run may check.
pub const MAX_CONTACT_PAIRS: usize = 20_000;
/// The highest [`Contacts::friction`].
pub const MAX_FRICTION: f64 = 10.0;
/// Most work a run spends looking for contacts (corners looked at and tree nodes visited).
const MAX_WORK: usize = 3_000_000_000;

/// Points of one shape nearer than this (mm) are one corner.
const WELD: f64 = 1e-5;
/// Two faces meeting at less than this (1 − cos) are one flat face.
const FLAT: f64 = 1e-6;
/// How far (mm) beside a triangle or past an edge's end a point still counts as on it.
const BESIDE: f64 = 1e-3;
/// How far a corner's neighbours may lie toward the face it meets (sine of the angle).
const LEAN: f64 = 0.1;
/// Edges nearer to parallel than this (sine) have no common normal to push along.
const PARALLEL: f64 = 1e-3;
/// Points of a shape looked at to tell whether it lies inside another.
const INSIDE_SAMPLES: usize = 64;

/// A closed triangle mesh fixed to a body, its triangles counter-clockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ContactShape {
    /// The body it moves with; `None` stands still.
    pub body: Option<usize>,
    /// From the body's centre of mass, in its axes (world for one that stands still), mm.
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

/// Two shapes (indices in [`Contacts::shapes`]) that may not pass through each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactPair {
    pub a: usize,
    pub b: usize,
    /// Whether a joint holds the two bodies together. Such a pair is checked only when it starts
    /// apart: a pin that fills its hole is held by the joint, not by the hole's wall.
    pub joined: bool,
}

/// The shapes that meet in a run ([`crate::simulate_with_contacts`]), and how they act on each
/// other.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Contacts {
    pub shapes: Vec<ContactShape>,
    pub pairs: Vec<ContactPair>,
    /// The share (0 to 1) of the speed two shapes meet with that they part with: 0 stays, 1 loses
    /// nothing.
    #[serde(default)]
    pub bounce: f64,
    /// How hard what slides is held, as a share (0 to [`MAX_FRICTION`]) of the force that presses
    /// the shapes together; the same for a body that stands still.
    #[serde(default)]
    pub friction: f64,
}

/// Why a pair is not checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skipped {
    /// The shapes pass into each other at the start.
    Overlapping,
    /// A joint holds the bodies together and they touch at the start.
    Joined,
}

/// The first time a pair met.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FirstTouch {
    /// Index in [`Contacts::pairs`].
    pub pair: usize,
    /// When (s).
    pub time: f64,
    /// How fast the shapes came together there (mm/s).
    pub speed: f64,
}

/// What a run's contacts did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ContactReport {
    /// The pairs that met, by time.
    pub touches: Vec<FirstTouch>,
    /// Pairs not checked.
    pub skipped: Vec<(usize, Skipped)>,
    /// How long the drives stood still because what they push could not move (s).
    pub waited: f64,
    /// Steps that ended with shapes still passing into each other.
    pub unresolved: usize,
}

/// Where a body is: its centre of mass and its axes (body → world).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pose {
    pub(crate) x: Vec3,
    pub(crate) rot: Mat3,
}

const STILL: Pose = Pose { x: Vec3::ZERO, rot: Mat3::IDENTITY };

impl Pose {
    fn point(&self, p: Vec3) -> Vec3 {
        self.x + self.rot.mul_vec(p)
    }
    fn back(&self, p: Vec3) -> Vec3 {
        self.rot.transpose().mul_vec(p - self.x)
    }
    /// The furthest a point within `radius` of the body's centre moves from `self` to `to`.
    fn travel(&self, to: &Pose, radius: f64) -> f64 {
        // ‖R₁ − R₀‖ is the Frobenius norm over √2 for two rotations.
        let turn: f64 = (0..3).map(|i| (to.rot.col(i) - self.rot.col(i)).len2()).sum();
        (to.x - self.x).len() + (0.5 * turn).sqrt() * radius
    }
}

fn pose_of(poses: &[Pose], body: Option<usize>) -> Pose {
    body.and_then(|b| poses.get(b).copied()).unwrap_or(STILL)
}

struct Face {
    at: [usize; 3],
    normal: Vec3,
}

/// A corner that sticks out, and the corners it shares an edge with.
struct Corner {
    at: usize,
    next: Vec<usize>,
}

/// An edge that sticks out, and the normals of its two faces.
struct Edge {
    at: [usize; 2],
    normals: [Vec3; 2],
}

struct Shape {
    body: Option<usize>,
    points: Vec<Vec3>,
    faces: Vec<Face>,
    corners: Vec<Corner>,
    edges: Vec<Edge>,
    /// Every edge, the ones inside a flat face too.
    lines: Vec<[usize; 2]>,
    face_tree: Bvh,
    edge_tree: Bvh,
    bounds: Aabb3,
    /// The furthest point from the body's centre.
    radius: f64,
}

/// `points` with the ones within [`WELD`] of each other made one: the points kept, and which one
/// each became.
fn weld(points: &[Vec3]) -> (Vec<Vec3>, Vec<usize>) {
    let cell = |v: f64| (v / (4.0 * WELD)).floor() as i64;
    let mut grid: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    let mut kept: Vec<Vec3> = Vec::new();
    let mut became = Vec::with_capacity(points.len());
    for p in points {
        // The cells within the distance: one, but at a cell's side.
        let range = |v: f64| cell(v - WELD)..=cell(v + WELD);
        let mut found = None;
        'cells: for x in range(p.x) {
            for y in range(p.y) {
                for z in range(p.z) {
                    let near = grid.get(&(x, y, z)).into_iter().flatten();
                    found = near.copied().find(|i| kept.get(*i).is_some_and(|q| q.dist(*p) <= WELD));
                    if found.is_some() {
                        break 'cells;
                    }
                }
            }
        }
        became.push(found.unwrap_or_else(|| {
            grid.entry((cell(p.x), cell(p.y), cell(p.z))).or_default().push(kept.len());
            kept.push(*p);
            kept.len() - 1
        }));
    }
    (kept, became)
}

fn box_of(points: impl IntoIterator<Item = Vec3>) -> Aabb3 {
    let mut b = Aabb3::EMPTY;
    for p in points {
        b.add(p);
    }
    b
}

fn boxes_apart(a: &Aabb3, b: &Aabb3, by: f64) -> bool {
    a.min.x > b.max.x + by
        || b.min.x > a.max.x + by
        || a.min.y > b.max.y + by
        || b.min.y > a.max.y + by
        || a.min.z > b.max.z + by
        || b.min.z > a.max.z + by
}

/// The box that holds `b` seen from other axes.
fn box_seen(b: &Aabb3, see: impl Fn(Vec3) -> Vec3) -> Aabb3 {
    let pick = |bit: bool, lo: f64, hi: f64| if bit { hi } else { lo };
    box_of(
        (0..8u8).map(|c| see(Vec3::new(pick(c & 1 != 0, b.min.x, b.max.x), pick(c & 2 != 0, b.min.y, b.max.y), pick(c & 4 != 0, b.min.z, b.max.z)))),
    )
}

impl Shape {
    fn new(index: usize, shape: &ContactShape, bodies: usize) -> Result<Shape> {
        let bad = |what: &str| DynamicsError::InvalidModel(format!("contact shape {index}: {what}"));
        if shape.body.is_some_and(|b| b >= bodies) {
            return Err(bad("its body does not exist"));
        }
        if !shape.positions.iter().all(|p| p.is_finite() && p.len() < MAX_MAGNITUDE) {
            return Err(bad("a position is not usable"));
        }
        let (points, became) = weld(&shape.positions);
        let at = |i: usize| points.get(i).copied().unwrap_or(Vec3::ZERO);
        let mut faces = Vec::with_capacity(shape.triangles.len());
        for t in &shape.triangles {
            let mut corner = [0; 3];
            for (slot, i) in corner.iter_mut().zip(t) {
                *slot = *became.get(*i as usize).ok_or_else(|| bad("a triangle names a position that does not exist"))?;
            }
            let [a, b, c] = corner;
            // A sliver with no area has no side.
            if a != b
                && b != c
                && a != c
                && let Some(normal) = (at(b) - at(a)).cross(at(c) - at(a)).normalized()
            {
                faces.push(Face { at: corner, normal });
            }
        }
        // Each edge's faces, and the corner of each opposite the edge.
        let mut sides: BTreeMap<[usize; 2], Vec<(usize, usize)>> = BTreeMap::new();
        for (f, face) in faces.iter().enumerate() {
            let [a, b, c] = face.at;
            for (p, q, opposite) in [(a, b, c), (b, c, a), (c, a, b)] {
                sides.entry([p.min(q), p.max(q)]).or_default().push((f, opposite));
            }
        }
        let mut edges = Vec::new();
        let mut next: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut sharp = vec![false; points.len()];
        for (line, side) in &sides {
            let [p, q] = *line;
            next.entry(p).or_default().push(q);
            next.entry(q).or_default().push(p);
            // An edge of an open mesh, or one more than two faces share, has no inside to tell: only
            // its ends are taken.
            let [(f, _), (g, across)] = side.as_slice() else {
                for end in line {
                    if let Some(s) = sharp.get_mut(*end) {
                        *s = true;
                    }
                }
                continue;
            };
            let (Some(f), Some(g)) = (faces.get(*f), faces.get(*g)) else { continue };
            let bent = f.normal.dot(g.normal) < 1.0 - FLAT;
            if bent && (at(*across) - at(p)).dot(f.normal) < 0.0 {
                edges.push(Edge { at: *line, normals: [f.normal, g.normal] });
                for end in line {
                    if let Some(s) = sharp.get_mut(*end) {
                        *s = true;
                    }
                }
            }
        }
        let corners = next.into_iter().filter(|(i, _)| sharp.get(*i) == Some(&true)).map(|(at, next)| Corner { at, next }).collect();
        let face_boxes: Vec<Aabb3> = faces.iter().map(|f| box_of(f.at.map(at))).collect();
        let edge_boxes: Vec<Aabb3> = edges.iter().map(|e| box_of(e.at.map(at))).collect();
        Ok(Shape {
            body: shape.body,
            bounds: box_of(points.iter().copied()),
            radius: points.iter().map(|p| p.len()).fold(0.0, f64::max),
            lines: sides.into_keys().collect(),
            face_tree: Bvh::new(&face_boxes),
            edge_tree: Bvh::new(&edge_boxes),
            points,
            faces,
            corners,
            edges,
        })
    }

    fn at(&self, i: usize) -> Vec3 {
        self.points.get(i).copied().unwrap_or(Vec3::ZERO)
    }

    fn least_width(&self) -> f64 {
        let s = self.bounds.size();
        s.x.min(s.y).min(s.z).max(0.0)
    }

    /// Whether `p` (in the shape's axes) is inside, by the faces a ray from it passes.
    fn holds(&self, p: Vec3) -> bool {
        // No axis, no diagonal: a ray that meets no edge of a part drawn on the axes.
        let way = Vec3::new(0.577_123, 0.211_377, 0.788_917);
        let mut inside = false;
        for f in &self.faces {
            let [a, b, c] = f.at.map(|i| self.at(i));
            let (e1, e2, s) = (b - a, c - a, p - a);
            let h = way.cross(e2);
            let det = e1.dot(h);
            if det == 0.0 {
                continue;
            }
            let u = s.dot(h) / det;
            let q = s.cross(e1);
            let v = way.dot(q) / det;
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && e2.dot(q) / det > 0.0 {
                inside = !inside;
            }
        }
        inside
    }

    /// How far `p`, on the face's plane, is inside the face's nearest side (negative: beside it).
    fn within_face(&self, face: &Face, p: Vec3) -> f64 {
        let [a, b, c] = face.at.map(|i| self.at(i));
        [(a, b), (b, c), (c, a)]
            .into_iter()
            .map(|(s, e)| face.normal.cross(e - s).normalized().map_or(f64::NEG_INFINITY, |inward| (p - s).dot(inward)))
            .fold(f64::INFINITY, f64::min)
    }
}

/// Whether the unit normal `n` lies between the two faces' normals of an edge.
fn between(n: Vec3, [p, q]: [Vec3; 2]) -> bool {
    let d = p.dot(q);
    let den = 1.0 - d * d;
    if !(den > 1e-12) {
        return false;
    }
    let (np, nq) = (n.dot(p), n.dot(q));
    (np - d * nq) / den >= -1e-3 && (nq - d * np) / den >= -1e-3
}

/// Two parts of a pair's shapes that may meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Feature {
    /// A corner and a face of the other shape; `of_a`: the corner is shape a's.
    Corner { of_a: bool, corner: usize, face: usize },
    /// An edge of each.
    Edges { a: usize, b: usize },
}

/// A feature measured with the bodies somewhere.
#[derive(Clone, Copy, Debug)]
struct Measured {
    gap: f64,
    /// From b toward a (world).
    normal: Vec3,
    /// Where (world).
    point: Vec3,
    /// Where on the face (its shape's axes), or how far (mm) along each edge.
    on: Vec3,
}

/// A place where two shapes touch, or are about to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Touch {
    /// Index in [`Contacts::pairs`].
    pub(crate) pair: usize,
    /// What touches there.
    pub(crate) feature: Feature,
    pub(crate) a: Option<usize>,
    pub(crate) b: Option<usize>,
    /// From b toward a (world).
    pub(crate) normal: Vec3,
    pub(crate) point: Vec3,
    /// How far apart; negative: passed into each other.
    pub(crate) gap: f64,
}

struct Pair {
    /// Index in [`Contacts::pairs`].
    index: usize,
    a: usize,
    b: usize,
    /// The gap it is kept at: 0, or what little the shapes overlap at the start.
    rest: f64,
    /// The deepest a start of a step is still taken as passed into from outside.
    recover: f64,
}

/// The shapes and pairs of a run, ready to look for contacts.
pub(crate) struct Detector {
    shapes: Vec<Shape>,
    pairs: Vec<Pair>,
    /// Pairs not checked.
    pub(crate) skipped: Vec<(usize, Skipped)>,
    work: Cell<usize>,
}

/// The features of one pair that may meet in a step, as measured at its start.
struct Close<'a> {
    pair: &'a Pair,
    a: &'a Shape,
    b: &'a Shape,
    features: Vec<Feature>,
    /// The poses at the step's start.
    from: (Pose, Pose),
}

/// What may meet in a step.
pub(crate) struct Near<'a>(Vec<Close<'a>>);

/// How far apart shapes may be and still count as touching, for a pair of them (mm).
fn slack(a: &Shape, b: &Shape) -> f64 {
    (1e-4 * a.least_width().min(b.least_width())).clamp(1e-3, 0.02)
}

fn measure(a: &Shape, b: &Shape, feature: Feature, pa: &Pose, pb: &Pose, way: Option<Vec3>) -> Option<Measured> {
    match feature {
        Feature::Corner { of_a, corner, face } => {
            let (cs, fs, pc, pf) = if of_a { (a, b, pa, pb) } else { (b, a, pb, pa) };
            let point = pc.point(cs.at(cs.corners.get(corner)?.at));
            let face = fs.faces.get(face)?;
            let on = pf.back(point);
            let gap = (on - fs.at(face.at[0])).dot(face.normal);
            let out = pf.rot.mul_vec(face.normal);
            Some(Measured { gap, normal: if of_a { out } else { -out }, point, on: on - face.normal * gap })
        }
        Feature::Edges { a: ea, b: eb } => {
            let (ea, eb) = (a.edges.get(ea)?, b.edges.get(eb)?);
            let [p1, q1] = ea.at.map(|i| pa.point(a.at(i)));
            let [p2, q2] = eb.at.map(|i| pb.point(b.at(i)));
            let (d1, d2) = ((q1 - p1).normalized()?, (q2 - p2).normalized()?);
            let cross = d1.cross(d2);
            if cross.len() < PARALLEL {
                return None;
            }
            let n = cross.normalized()?;
            let normal = match way {
                Some(w) => {
                    if n.dot(w) < 0.0 {
                        -n
                    } else {
                        n
                    }
                }
                // The way out of b's edge that is the way into a's.
                None => {
                    let of_a = ea.normals.map(|m| pa.rot.mul_vec(m));
                    let of_b = eb.normals.map(|m| pb.rot.mul_vec(m));
                    [n, -n].into_iter().find(|n| between(*n, of_b) && between(-*n, of_a))?
                }
            };
            let r = p1 - p2;
            let c = d1.dot(d2);
            let den = 1.0 - c * c;
            let (r1, r2) = (r.dot(d1), r.dot(d2));
            let s = (c * r2 - r1) / den;
            let t = (r2 - c * r1) / den;
            let (on_a, on_b) = (p1 + d1 * s, p2 + d2 * t);
            Some(Measured { gap: (on_a - on_b).dot(normal), normal, point: (on_a + on_b) * 0.5, on: Vec3::new(s, t, 0.0) })
        }
    }
}

/// Whether `on` of a measured feature is on the face or on both edges.
fn lies_on(a: &Shape, b: &Shape, feature: Feature, on: Vec3) -> bool {
    match feature {
        Feature::Corner { of_a, face, .. } => {
            let s = if of_a { b } else { a };
            s.faces.get(face).is_some_and(|f| s.within_face(f, on) >= -BESIDE)
        }
        Feature::Edges { a: ea, b: eb } => {
            let on_edge =
                |s: &Shape, e: usize, at: f64| s.edges.get(e).is_some_and(|e| at >= -BESIDE && at <= s.at(e.at[0]).dist(s.at(e.at[1])) + BESIDE);
            on_edge(a, ea, on.x) && on_edge(b, eb, on.y)
        }
    }
}

/// Whether the corner's neighbours lie on its side of the face it meets: the corner is what
/// meets first there.
fn leads(s: &Shape, corner: &Corner, pose: &Pose, toward: Vec3) -> bool {
    let at = s.at(corner.at);
    corner.next.iter().all(|w| (s.at(*w) - at).normalized().is_none_or(|d| pose.rot.mul_vec(d).dot(toward) >= -LEAN))
}

impl Detector {
    /// Checks the shapes, and leaves out the pairs that can't be kept apart from `start`.
    pub(crate) fn new(contacts: &Contacts, start: &[Pose]) -> Result<Detector> {
        if !(0.0..=1.0).contains(&contacts.bounce) || !(0.0..=MAX_FRICTION).contains(&contacts.friction) {
            return Err(DynamicsError::InvalidModel(format!("contacts bounce 0 to 1 and have a friction of 0 to {MAX_FRICTION}")));
        }
        let triangles = contacts.shapes.iter().map(|s| s.triangles.len()).fold(0, usize::saturating_add);
        if triangles > MAX_CONTACT_TRIANGLES {
            return Err(DynamicsError::TooLarge(format!("{triangles} contact triangles, at most {MAX_CONTACT_TRIANGLES}")));
        }
        if contacts.pairs.len() > MAX_CONTACT_PAIRS {
            return Err(DynamicsError::TooLarge(format!("{} contact pairs, at most {MAX_CONTACT_PAIRS}", contacts.pairs.len())));
        }
        let shapes = contacts.shapes.iter().enumerate().map(|(i, s)| Shape::new(i, s, start.len())).collect::<Result<Vec<_>>>()?;
        let mut out = Detector { shapes, pairs: Vec::new(), skipped: Vec::new(), work: Cell::new(0) };
        for (index, p) in contacts.pairs.iter().enumerate() {
            let (Some(a), Some(b)) = (out.shapes.get(p.a), out.shapes.get(p.b)) else {
                return Err(DynamicsError::InvalidModel(format!("contact pair {index}: a shape does not exist")));
            };
            // Shapes of one body, or of none, never move against each other.
            if a.body == b.body {
                continue;
            }
            let (pa, pb) = (pose_of(start, a.body), pose_of(start, b.body));
            let slack = slack(a, b);
            let mut pair = Pair { index, a: p.a, b: p.b, rest: 0.0, recover: (0.02 * a.least_width().min(b.least_width())).clamp(0.02, 0.3) };
            let mut least = f64::INFINITY;
            if !boxes_apart(&box_seen(&a.bounds, |v| pa.point(v)), &box_seen(&b.bounds, |v| pb.point(v)), slack) {
                if out.overlapping(a, b, &pa, &pb, slack)? {
                    out.skipped.push((index, Skipped::Overlapping));
                    continue;
                }
                for f in out.features(a, b, &pa, &pb, slack, slack)? {
                    if let Some(m) = measure(a, b, f, &pa, &pb, None)
                        && lies_on(a, b, f, m.on)
                    {
                        least = least.min(m.gap);
                    }
                }
            }
            if p.joined && least <= slack {
                out.skipped.push((index, Skipped::Joined));
                continue;
            }
            pair.rest = least.min(0.0);
            out.pairs.push(pair);
        }
        Ok(out)
    }

    fn spend(&self, work: usize) -> Result<()> {
        self.work.set(self.work.get().saturating_add(work));
        if self.work.get() > MAX_WORK {
            return Err(DynamicsError::TooLarge(
                "the contacts between these parts take too long to follow: simulate a shorter time or fewer parts".into(),
            ));
        }
        Ok(())
    }

    /// Whether the shapes pass into each other by more than `slack`.
    fn overlapping(&self, a: &Shape, b: &Shape, pa: &Pose, pb: &Pose, slack: f64) -> Result<bool> {
        for (s, o, ps, po) in [(a, b, pa, pb), (b, a, pb, pa)] {
            // An edge of one through a face of the other.
            let through = Cell::new(false);
            let mut visits = s.lines.len();
            for line in &s.lines {
                let [p, q] = line.map(|i| po.back(ps.point(s.at(i))));
                let reach = box_of([p, q]);
                o.face_tree.visit(
                    |node| {
                        visits += 1;
                        !through.get() && !boxes_apart(node, &reach, 0.0)
                    },
                    |f| {
                        let Some(face) = o.faces.get(f as usize) else { return };
                        let from = o.at(face.at[0]);
                        let (dp, dq) = ((p - from).dot(face.normal), (q - from).dot(face.normal));
                        if dp.min(dq) < -slack && dp.max(dq) > slack {
                            let at = p + (q - p) * (dp / (dp - dq));
                            through.set(through.get() || o.within_face(face, at) > slack);
                        }
                    },
                );
                if through.get() {
                    return Ok(true);
                }
            }
            self.spend(visits)?;
            // One inside the other, or two that coincide: a point just under a face.
            let every = s.faces.len().div_ceil(INSIDE_SAMPLES).max(1);
            for f in s.faces.iter().step_by(every) {
                let [x, y, z] = f.at.map(|i| s.at(i));
                let under = (x + y + z) * (1.0 / 3.0) - f.normal * (2.0 * slack);
                // In a part thinner than that, the point is out on the other side.
                if o.holds(po.back(ps.point(under))) && s.holds(under) {
                    return Ok(true);
                }
            }
            self.spend(o.faces.len().saturating_mul(INSIDE_SAMPLES))?;
        }
        Ok(false)
    }

    /// The features of the two shapes within `margin` of each other, or passed into each other by
    /// at most `deepest`.
    fn features(&self, a: &Shape, b: &Shape, pa: &Pose, pb: &Pose, margin: f64, deepest: f64) -> Result<Vec<Feature>> {
        let mut out = Vec::new();
        let visits = Cell::new(a.corners.len() + b.corners.len() + a.edges.len());
        let visit = || visits.set(visits.get() + 1);
        let reach = margin.max(deepest);
        for (of_a, s, o, ps, po) in [(true, a, b, pa, pb), (false, b, a, pb, pa)] {
            for (i, corner) in s.corners.iter().enumerate() {
                let at = po.back(ps.point(s.at(corner.at)));
                let spot = box_of([at]);
                if boxes_apart(&spot, &o.bounds, reach) {
                    continue;
                }
                o.face_tree.visit(
                    |node| {
                        visit();
                        !boxes_apart(node, &spot, reach)
                    },
                    |f| {
                        visit();
                        let Some(face) = o.faces.get(f as usize) else { return };
                        let gap = (at - o.at(face.at[0])).dot(face.normal);
                        if gap <= margin && gap >= -deepest && leads(s, corner, ps, po.rot.mul_vec(face.normal)) {
                            out.push(Feature::Corner { of_a, corner: i, face: f as usize });
                        }
                    },
                );
            }
        }
        for (i, edge) in a.edges.iter().enumerate() {
            let span = box_of(edge.at.map(|k| pb.back(pa.point(a.at(k)))));
            if boxes_apart(&span, &b.bounds, reach) {
                continue;
            }
            b.edge_tree.visit(
                |node| {
                    visit();
                    !boxes_apart(node, &span, reach)
                },
                |j| {
                    visit();
                    let other = b.edges.get(j as usize).map(|e| box_of(e.at.map(|k| b.at(k))));
                    if other.is_some_and(|o| !boxes_apart(&o, &span, reach)) {
                        out.push(Feature::Edges { a: i, b: j as usize });
                    }
                },
            );
        }
        self.spend(visits.get())?;
        Ok(out)
    }

    /// What may meet while the bodies go from `from` to `to`.
    pub(crate) fn near(&self, from: &[Pose], to: &[Pose]) -> Result<Near<'_>> {
        let travel: Vec<f64> = self.shapes.iter().map(|s| pose_of(from, s.body).travel(&pose_of(to, s.body), s.radius)).collect();
        // What is met may be pushed on, as fast as the fastest.
        let fastest = travel.iter().copied().fold(0.0, f64::max);
        let boxes: Vec<Aabb3> = self
            .shapes
            .iter()
            .map(|s| {
                let p = pose_of(from, s.body);
                box_seen(&s.bounds, |v| p.point(v))
            })
            .collect();
        let mut out = Vec::new();
        for pair in &self.pairs {
            let (Some(a), Some(b), Some(ba), Some(bb)) = (self.shapes.get(pair.a), self.shapes.get(pair.b), boxes.get(pair.a), boxes.get(pair.b))
            else {
                continue;
            };
            let own = travel.get(pair.a).copied().unwrap_or(0.0) + travel.get(pair.b).copied().unwrap_or(0.0);
            let margin = own + fastest + 0.01;
            if boxes_apart(ba, bb, margin) {
                continue;
            }
            let (pa, pb) = (pose_of(from, a.body), pose_of(from, b.body));
            let features = self.features(a, b, &pa, &pb, margin, pair.recover)?;
            if !features.is_empty() {
                out.push(Close { pair, a, b, features, from: (pa, pb) });
            }
        }
        self.spend(self.pairs.len())?;
        Ok(Near(out))
    }
}

/// Touches of one pair kept: the deepest, then the ones furthest from those kept.
const MAX_TOUCHES: usize = 12;

impl Near<'_> {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The places where the shapes touch, have passed into each other, or are within `within` of it
    /// with the bodies at `poses`.
    pub(crate) fn touches(&self, poses: &[Pose], within: f64) -> Vec<Touch> {
        let mut out = Vec::new();
        for close in &self.0 {
            let (a, b) = (close.a, close.b);
            let (pa, pb) = (pose_of(poses, a.body), pose_of(poses, b.body));
            let mut found: Vec<Touch> = Vec::new();
            for f in &close.features {
                let Some(now) = measure(a, b, *f, &pa, &pb, None) else { continue };
                let gap = now.gap - close.pair.rest;
                if gap > within {
                    continue;
                }
                let Some(was) = measure(a, b, *f, &close.from.0, &close.from.1, Some(now.normal)) else { continue };
                let on_now = lies_on(a, b, *f, now.on);
                let met = if was.gap - close.pair.rest <= BESIDE {
                    // Touching already: on the face then, or slid onto it since.
                    let on_then = lies_on(a, b, *f, was.on);
                    if was.gap - close.pair.rest >= -BESIDE { on_now || on_then } else { on_then && was.gap >= -close.pair.recover }
                } else if gap < 0.0 {
                    // Passed since: where, on the way.
                    let s = was.gap / (was.gap - now.gap);
                    lies_on(a, b, *f, was.on + (now.on - was.on) * s)
                } else {
                    on_now
                };
                if met {
                    found.push(Touch { pair: close.pair.index, feature: *f, a: a.body, b: b.body, normal: now.normal, point: now.point, gap });
                }
            }
            spread(&mut found);
            out.append(&mut found);
        }
        out
    }
}

/// Keeps at most [`MAX_TOUCHES`] of a pair's touches: the deepest, then one after another the
/// touch furthest from those kept, in place or in direction. The ones left out are looked at again
/// after the bodies have moved, and the deepest of them is kept then.
fn spread(found: &mut Vec<Touch>) {
    if found.len() <= MAX_TOUCHES {
        return;
    }
    let size = box_of(found.iter().map(|t| t.point)).size().len().max(1e-6);
    let apart = |p: &Touch, q: &Touch| p.point.dist(q.point) + size * (p.normal - q.normal).len();
    let mut rest = std::mem::take(found);
    let mut next = (0..rest.len()).min_by(|i, j| {
        let gap = |k: &usize| rest.get(*k).map_or(f64::INFINITY, |t| t.gap);
        gap(i).total_cmp(&gap(j))
    });
    let mut far = vec![f64::INFINITY; rest.len()];
    while let Some(i) = next {
        if i >= rest.len() || found.len() >= MAX_TOUCHES {
            break;
        }
        let kept = rest.swap_remove(i);
        far.swap_remove(i);
        for (d, t) in far.iter_mut().zip(&rest) {
            *d = d.min(apart(&kept, t));
        }
        found.push(kept);
        next = (0..far.len()).max_by(|i, j| {
            let d = |k: &usize| far.get(*k).copied().unwrap_or(0.0);
            d(i).total_cmp(&d(j))
        });
    }
}
