//! The bodies of the design as the shapes a simulation keeps apart (`motion.simulate`'s
//! `contact`): each is the mesh contact sets check, fixed to the rigid group its occurrence is in.

use std::collections::BTreeSet;

use cad_values::Vec3;
use solidcraft_doc::apply_point;
use solidcraft_dynamics::{ContactPair, ContactReport, ContactShape, Contacts, Skipped};
use solidcraft_geom::Vec3Geom;

use super::{Mapping, frame_parts};
use crate::cmd::motion::contact_sweep::ContactGeometry;
use crate::schema::motion_simulate::{ContactBody, ContactIgnored, ContactTouch, SimulatedContact};
use crate::{Result, Session};

/// Pairs named in one warning.
const NAMED: usize = 3;

pub(super) struct Meeting {
    pub(super) contacts: Contacts,
    /// Each shape's body.
    bodies: Vec<ContactBody>,
    /// The bodies as messages name them.
    names: Vec<String>,
}

/// The shapes that may meet; `None` when there are none, or when the bodies can't be taken as
/// shapes (a warning then says why, and the run goes on without contact).
pub(super) fn between(s: &Session, map: &Mapping, warnings: &mut Vec<String>) -> Result<Option<Meeting>> {
    // Where the parts are shown, as the model has them.
    let mut placed = s.scratch();
    let doc = placed.doc_mut();
    for o in &mut doc.occurrences {
        if let Some(m) = s.pending_moves.get(&o.id) {
            o.transform = *m;
        }
    }
    let a = &s.doc.assembly;
    let sets: Vec<Vec<u64>> = if a.contact_enabled && !a.contact_all && a.contact_sets.iter().any(|c| !c.suppressed) {
        a.contact_sets.iter().filter(|c| !c.suppressed).map(|c| c.occurrences.clone()).collect()
    } else {
        vec![std::iter::once(0).chain(s.doc.active_occurrences().map(|o| o.id)).collect()]
    };
    let found = ContactGeometry::of_sets(&placed, &sets).and_then(|g| g.solids(&placed));
    let (solids, pairs) = match found {
        Ok(found) => found,
        Err(e) => {
            warnings.push(format!("the parts pass through each other in this run, contact could not be used: {e}"));
            return Ok(None);
        }
    };
    let mut joined = BTreeSet::new();
    for (id, _) in &map.joints {
        let Some(j) = s.doc.assembly.joints.iter().find(|j| j.id == *id) else { continue };
        if let (Some(a), Some(b)) = (map.group_of.get(&j.a.occurrence), map.group_of.get(&j.b.occurrence)) {
            joined.insert((*a.min(b), *a.max(b)));
        }
    }
    let mut groups = Vec::with_capacity(solids.len());
    let mut out = Meeting { contacts: Contacts::default(), bodies: Vec::new(), names: Vec::new() };
    for solid in &solids {
        let group = map.group_of.get(&solid.occurrence).copied();
        let body = group.and_then(|g| map.bodies.get(&g));
        let positions = solid.mesh.positions.iter().map(|p| {
            let world = apply_point(&solid.frame, *p);
            body.map_or(world, |b| b.axes.transpose().mul_vec(world - b.center))
        });
        // A mirrored placement turns the triangles inside out.
        let (_, x, y, z) = frame_parts(&solid.frame);
        let mirrored = x.cross(y).dot(z) < 0.0;
        let triangles = solid.mesh.triangles.iter().map(|[a, b, c]| if mirrored { [*a, *c, *b] } else { [*a, *b, *c] });
        out.contacts.shapes.push(ContactShape {
            body: body.map(|b| b.index),
            positions: positions.collect::<Vec<Vec3>>(),
            triangles: triangles.collect(),
        });
        let occurrence = s.doc.occurrences.iter().find(|o| o.id == solid.occurrence).map(|o| o.name.as_str());
        out.names.push(occurrence.map_or_else(|| format!("`{}`", solid.name), |o| format!("`{o}`")));
        out.bodies.push(ContactBody { body: solid.name.clone(), occurrence: solid.occurrence });
        groups.push(group);
    }
    for (a, b) in pairs {
        let (Some(ga), Some(gb)) = (groups.get(a).copied().flatten(), groups.get(b).copied().flatten()) else { continue };
        if ga == gb || (!map.bodies.contains_key(&ga) && !map.bodies.contains_key(&gb)) {
            continue;
        }
        out.contacts.pairs.push(ContactPair { a, b, joined: joined.contains(&(ga.min(gb), ga.max(gb))) });
    }
    Ok((!out.contacts.pairs.is_empty()).then_some(out))
}

impl Meeting {
    fn pair(&self, index: usize) -> Option<(ContactBody, ContactBody, String)> {
        let p = self.contacts.pairs.get(index)?;
        let name = |i: usize| self.names.get(i).cloned().unwrap_or_default();
        Some((self.bodies.get(p.a)?.clone(), self.bodies.get(p.b)?.clone(), format!("{} and {}", name(p.a), name(p.b))))
    }

    /// The run's contacts in the design's names, with what to say about them.
    pub(super) fn report(&self, r: &ContactReport, warnings: &mut Vec<String>) -> SimulatedContact {
        let touches =
            r.touches.iter().filter_map(|t| self.pair(t.pair).map(|(a, b, _)| ContactTouch { a, b, time: t.time, speed: t.speed })).collect();
        let mut overlapping = Vec::new();
        let mut ignored = Vec::new();
        for (index, why) in &r.skipped {
            let Some((a, b, names)) = self.pair(*index) else { continue };
            let why = match why {
                Skipped::Overlapping => {
                    if !overlapping.contains(&names) {
                        overlapping.push(names);
                    }
                    "overlapping"
                }
                Skipped::Joined => "joined",
            };
            ignored.push(ContactIgnored { a, b, why: why.into() });
        }
        if !overlapping.is_empty() {
            let more = overlapping.len().saturating_sub(NAMED);
            let named = overlapping.iter().take(NAMED).cloned().collect::<Vec<_>>().join("; ");
            let more = if more > 0 { format!("; and {more} more") } else { String::new() };
            warnings.push(format!("parts that overlap at the start pass through each other in this run: {named}{more}"));
        }
        if r.waited > 1e-6 {
            warnings.push(format!("a motor or drive was blocked by a part for {:.2} s of this run", r.waited));
        }
        if r.unresolved > 0 {
            warnings.push("some parts were pushed into each other with nowhere to go: they overlap for a moment in this run".to_string());
        }
        SimulatedContact { touches, ignored, drives_waited: r.waited }
    }
}
