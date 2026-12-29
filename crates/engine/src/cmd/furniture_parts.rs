//! Furniture hardware for `parts.insert`: cup hinges, drawer slides, sliding door tracks, handles,
//! knobs, shelf pins, cam fittings, confirmat screws, corner brackets, feet and wooden dowels. Each is a plain envelope drawn from the sizes the trade shares
//! (a 35 mm cup, rows of holes 32 mm apart, a 45 mm slide), of no maker's own design, to place and
//! count hardware with.
//!
//! Part frames, z = 0 the face the part is fixed to and +z out of it:
//! - a cup hinge sits on the closed door's inner face, its cup's middle at the origin, the door's
//!   hinge edge towards −x and the cupboard towards +z;
//! - a slide's back lies on the cupboard's side, half its height at the origin, running along +x;
//! - a handle's bar runs along x, its two screws as far on either side of the origin;
//! - a foot stands down −z from the board it carries; a cam and a pin go into the board, down −z;
//! - a push latch goes into the board's front edge, down −z, and its tip stands out as far as the
//!   closed door is kept from the cupboard, which is how far a touch presses the door in;
//! - a door track runs along +x, half its width at the origin, its channels open towards +z;
//! - a corner bracket's one leg lies on z = 0 along +x, the other stands on x = 0 along +z;
//! - a confirmat screw goes in down −z, its head flush with the board.

use serde_json::{Value, json};

use super::{Foot, Head, Shape, cyl, first_length, need_size, revolve, run};
use crate::{Result, Session};

/// The families: (id, name, standard), as `parts.library` lists them.
pub(super) const FAMILIES: [(&str, &str, &str); 20] = [
    ("cup_hinge_full", "Cup hinge, door over the side", ""),
    ("cup_hinge_half", "Cup hinge, two doors on one side", ""),
    ("cup_hinge_inset", "Cup hinge, door between the sides", ""),
    ("drawer_slide", "Drawer slide", ""),
    ("push_latch", "Push latch", ""),
    ("cup_hinge_free_full", "Cup hinge without spring, door over the side", ""),
    ("cup_hinge_free_half", "Cup hinge without spring, two doors on one side", ""),
    ("cup_hinge_free_inset", "Cup hinge without spring, door between the sides", ""),
    ("drawer_slide_push", "Push-to-open drawer slide", ""),
    ("door_track_top", "Sliding door track, top, two doors", ""),
    ("door_track_bottom", "Sliding door track, bottom, two doors", ""),
    ("bar_handle", "Bar handle", ""),
    ("knob", "Round knob", ""),
    ("shelf_pin", "Shelf pin", ""),
    ("cam_fitting", "Cam fitting", ""),
    ("confirmat_screw", "Confirmat screw", ""),
    ("corner_bracket", "Corner bracket", ""),
    ("furniture_foot", "Furniture foot", ""),
    ("wooden_dowel", "Wooden dowel", ""),
    ("castor", "Castor", ""),
];

/// From the middle of a hinge's cup to the door's edge, in mm.
const CUP_TO_EDGE: f64 = 22.5;
const CUP: (f64, f64) = (35.0, 11.5);

/// How much of the cupboard's side a door on each hinge covers, in mm; less than 0 is the gap beside
/// a door between the sides.
fn overlay(family: &str) -> Option<f64> {
    match family {
        "cup_hinge_full" | "cup_hinge_free_full" => Some(16.0),
        "cup_hinge_half" | "cup_hinge_free_half" => Some(7.0),
        "cup_hinge_inset" | "cup_hinge_free_inset" => Some(-2.0),
        _ => None,
    }
}

const SLIDE_LENGTHS: [f64; 8] = [250.0, 300.0, 350.0, 400.0, 450.0, 500.0, 550.0, 600.0];
/// A slide's height and how far it stands off the side, in mm.
const SLIDE: (f64, f64) = (45.0, 12.7);

/// The lengths a door track is sold in, in mm; it is cut to any other.
const TRACK_LENGTHS: [f64; 7] = [1000.0, 1200.0, 1500.0, 1800.0, 2000.0, 2500.0, 3000.0];
/// A door track's width, the wall of its channels and the height of the top and the bottom one, in
/// mm. Each of its two channels takes a door 18 mm thick or less.
const TRACK: (f64, f64, f64, f64) = (45.0, 1.5, 30.0, 8.0);

/// Confirmat screws, in mm: thread, head, the hex key and how deep it goes in.
const CONFIRMAT: [(f64, f64, f64, f64); 3] = [(5.0, 8.0, 3.0, 2.5), (6.3, 10.0, 4.0, 3.0), (7.0, 10.0, 4.0, 3.0)];
const CONFIRMAT_SIZES: [f64; 3] = [5.0, 6.3, 7.0];
const CONFIRMAT_LENGTHS: [f64; 4] = [40.0, 50.0, 60.0, 70.0];

/// The legs of the corner brackets, in mm.
const BRACKETS: [f64; 4] = [25.0, 30.0, 40.0, 50.0];
/// A corner bracket's width, thickness and screw holes, in mm.
const BRACKET: (f64, f64, f64) = (16.0, 2.0, 4.5);

/// A push latch: its barrel, how deep it goes in, its tip and how far that stands out, in mm.
const LATCH: (f64, f64, f64, f64) = (10.0, 50.0, 6.0, 3.0);

/// The distances between a handle's screws, in mm: whole numbers of 32.
const HANDLES: [f64; 7] = [96.0, 128.0, 160.0, 192.0, 224.0, 256.0, 320.0];
/// A handle's bar and how far it stands off the door, in mm.
const HANDLE: (f64, f64) = (12.0, 32.0);

const KNOBS: [f64; 3] = [25.0, 30.0, 35.0];
const FEET: [f64; 4] = [60.0, 80.0, 100.0, 150.0];
const CASTORS: [f64; 3] = [35.0, 50.0, 75.0];
const DOWELS: [f64; 3] = [6.0, 8.0, 10.0];
const DOWEL_LENGTHS: [f64; 6] = [25.0, 30.0, 35.0, 40.0, 50.0, 60.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hardware {
    /// `side` is where the cupboard's side has its inner face, on x.
    CupHinge {
        side: f64,
    },
    Slide {
        len: f64,
    },
    /// A sliding door's track; `top` is the one its doors hang in or are guided by.
    Track {
        len: f64,
        top: bool,
    },
    Bracket {
        leg: f64,
    },
    Handle {
        spacing: f64,
    },
    Knob {
        d: f64,
    },
    ShelfPin,
    Latch,
    Cam,
    Stand {
        h: f64,
    },
    Castor {
        d: f64,
    },
}

/// Whether the family is furniture hardware.
pub fn is_furniture(family: &str) -> bool {
    FAMILIES.iter().any(|f| f.0 == family)
}

/// The sizes a family comes in, each its number in mm.
fn sizes(family: &str) -> &'static [f64] {
    match family {
        _ if overlay(family).is_some() => &[CUP.0],
        "drawer_slide" | "drawer_slide_push" => &[SLIDE.0],
        "door_track_top" | "door_track_bottom" => &[TRACK.0],
        "confirmat_screw" => &CONFIRMAT_SIZES,
        "corner_bracket" => &BRACKETS,
        "push_latch" => &[LATCH.0],
        "bar_handle" => &HANDLES,
        "knob" => &KNOBS,
        "shelf_pin" => &[5.0],
        "cam_fitting" => &[15.0],
        "furniture_foot" => &FEET,
        "wooden_dowel" => &DOWELS,
        "castor" => &CASTORS,
        _ => &[],
    }
}

/// A family's size from the number written in `size` (`160`, `160.0`).
fn listed(family: &str, size: &str) -> Option<f64> {
    let asked: f64 = size.trim().trim_start_matches(['d', 'D', 'Ø']).trim().parse().ok()?;
    sizes(family).iter().copied().find(|known| (known - asked).abs() < 1e-9)
}

/// A size as `parts.library` lists it, from any way to write it.
pub(super) fn canonical_size(family: &str, size: &str) -> Option<String> {
    listed(family, size).map(|known| known.to_string())
}

pub(super) fn lengths(family: &str) -> Option<&'static [f64]> {
    match family {
        "drawer_slide" | "drawer_slide_push" => Some(&SLIDE_LENGTHS),
        "door_track_top" | "door_track_bottom" => Some(&TRACK_LENGTHS),
        "confirmat_screw" => Some(&CONFIRMAT_LENGTHS),
        "wooden_dowel" => Some(&DOWEL_LENGTHS),
        _ => None,
    }
}

/// The physical material a part of the family is given when the call names none.
pub(super) fn material(family: &str) -> &'static str {
    match family {
        "bar_handle" | "knob" => "Stainless Steel",
        "door_track_top" | "door_track_bottom" => "Aluminum",
        "furniture_foot" | "push_latch" => "ABS Plastic",
        "wooden_dowel" => "Oak",
        _ => "Steel",
    }
}

/// The name its parts are given.
pub(super) fn label(family: &str) -> Option<&'static str> {
    Some(match family {
        "cup_hinge_full" => "Cup Hinge",
        "cup_hinge_half" => "Cup Hinge Half Overlay",
        "cup_hinge_inset" => "Cup Hinge Inset",
        "drawer_slide" => "Drawer Slide",
        "push_latch" => "Push Latch",
        "cup_hinge_free_full" => "Free Cup Hinge",
        "cup_hinge_free_half" => "Free Cup Hinge Half Overlay",
        "cup_hinge_free_inset" => "Free Cup Hinge Inset",
        "drawer_slide_push" => "Push Drawer Slide",
        "door_track_top" => "Door Track Top",
        "door_track_bottom" => "Door Track Bottom",
        "confirmat_screw" => "Confirmat Screw",
        "corner_bracket" => "Corner Bracket",
        "bar_handle" => "Bar Handle",
        "knob" => "Knob",
        "shelf_pin" => "Shelf Pin",
        "cam_fitting" => "Cam Fitting",
        "furniture_foot" => "Furniture Foot",
        "wooden_dowel" => "Wooden Dowel",
        "castor" => "Castor",
        _ => return None,
    })
}

/// A family's rows for `parts.library`. `d` is the hole a part goes into, where it goes into one.
pub(super) fn rows(family: &str) -> Vec<Value> {
    let row = |size: f64| {
        let mut row = match family {
            "push_latch" => json!({"d": size, "drill_depth": LATCH.1, "projection": LATCH.3}),
            "drawer_slide" | "drawer_slide_push" => json!({"height": SLIDE.0, "thickness": SLIDE.1}),
            "door_track_top" => json!({"width": TRACK.0, "height": TRACK.2}),
            "door_track_bottom" => json!({"width": TRACK.0, "height": TRACK.3}),
            "confirmat_screw" => {
                let (_, head, key, deep) = confirmat(size);
                json!({"d": size, "head_diameter": head, "socket": key, "socket_depth": deep})
            }
            "corner_bracket" => json!({"height": size, "width": BRACKET.0, "thickness": BRACKET.1}),
            "bar_handle" => json!({"hole_spacing": size, "outer": HANDLE.0, "projection": HANDLE.1}),
            "knob" => json!({"outer": size, "projection": knob_height(size)}),
            "shelf_pin" => json!({"d": size}),
            "cam_fitting" => json!({"d": size, "height": CAM}),
            "furniture_foot" => json!({"height": size}),
            "wooden_dowel" => json!({"d": size}),
            "castor" => json!({"outer": size, "height": castor_height(size)}),
            _ => json!({"d": size, "cup_depth": CUP.1, "overlay": overlay(family)}),
        };
        row["size"] = json!(size.to_string());
        row
    };
    sizes(family).iter().map(|size| row(*size)).collect()
}

/// The confirmat screw of a listed thread.
fn confirmat(d: f64) -> (f64, f64, f64, f64) {
    CONFIRMAT.into_iter().find(|row| row.0 == d).unwrap_or(CONFIRMAT[2])
}

/// How high a cam is, in mm.
const CAM: f64 = 12.5;

fn knob_height(d: f64) -> f64 {
    0.8 * d
}

fn castor_height(d: f64) -> f64 {
    1.25 * d + 10.0
}

/// The shape of one part of the family; `None` for a family that is not furniture's.
pub(super) fn shape(family: &str, size: &str, length: Option<f64>) -> Option<std::result::Result<Shape, String>> {
    if !is_furniture(family) {
        return None;
    }
    let Some(size) = listed(family, size) else { return Some(Err(need_size(label(family).unwrap_or(family), size))) };
    let hardware = match family {
        "push_latch" => Hardware::Latch,
        "drawer_slide" | "drawer_slide_push" => Hardware::Slide { len: length.unwrap_or(450.0) },
        "bar_handle" => Hardware::Handle { spacing: size },
        "knob" => Hardware::Knob { d: size },
        "shelf_pin" => Hardware::ShelfPin,
        "cam_fitting" => Hardware::Cam,
        "furniture_foot" => Hardware::Stand { h: size },
        "castor" => Hardware::Castor { d: size },
        "door_track_top" | "door_track_bottom" => Hardware::Track { len: length.unwrap_or(2000.0), top: family == "door_track_top" },
        "corner_bracket" => Hardware::Bracket { leg: size },
        "confirmat_screw" => {
            let (d, dk, key, deep) = confirmat(size);
            let len = length.unwrap_or(50.0);
            if len < 20.0 {
                return Some(Err(format!("a confirmat screw is at least 20 mm long (it is {len} mm)")));
            }
            let head = Head::Countersunk { dk, k: (dk - d) / 2.0, rim: 0.0 };
            return Some(Ok(Shape::Screw { d, pitch: None, len, head, socket: Some((key, deep)), tip: 1.5 }));
        }
        "wooden_dowel" => {
            let len = length.unwrap_or_else(|| first_length(&DOWEL_LENGTHS, 3.7 * size));
            return Some(Ok(Shape::Rod { d: size, pitch: None, len, socket: None, foot: Foot::Flat { chamfer: 1.0_f64.min(len / 4.0) } }));
        }
        _ => Hardware::CupHinge { side: overlay(family).unwrap_or_default() - CUP_TO_EDGE },
    };
    Some(Ok(Shape::Furniture(hardware)))
}

/// The length of a part that comes in several.
pub(super) fn length(hardware: Hardware) -> Option<f64> {
    match hardware {
        Hardware::Slide { len } | Hardware::Track { len, .. } => Some(len),
        _ => None,
    }
}

/// A box from `low` to `high`, new or joined to the part.
fn block(s: &mut Session, low: [f64; 3], high: [f64; 3], op: &str, body_name: Option<&str>) -> Result<()> {
    let [length, width, height] = [0, 1, 2].map(|k| format!("{} mm", high[k] - low[k]));
    let mut params = json!({"length": length, "width": width, "height": height, "corner": low, "operation": op});
    if let Some(name) = body_name {
        params["body_name"] = json!(name);
    }
    run(s, "solid.box", params)?;
    Ok(())
}

pub(super) fn build(s: &mut Session, hardware: Hardware, body_name: Option<&str>) -> Result<()> {
    match hardware {
        Hardware::CupHinge { side } => {
            let r = CUP.0 / 2.0;
            revolve(s, &[(0.0, -CUP.1), (r, -CUP.1), (r, 0.0), (0.0, 0.0)], "new", body_name)?;
            // The cup's plate on the door, clear of the cupboard's side, the plate on that side 37 mm
            // in, and the arm between them.
            block(s, [side.max(-14.0), -31.0, -1.0], [14.0, 31.0, 1.5], "join", None)?;
            block(s, [side + 8.0, -7.0, 0.5], [side + 19.0, 7.0, 62.0], "join", None)?;
            block(s, [side, -25.0, 28.0], [side + 9.0, 25.0, 46.0], "join", None)
        }
        Hardware::Slide { len } => {
            let (half, out) = (SLIDE.0 / 2.0, SLIDE.1);
            block(s, [0.0, -half, 0.0], [len, half, 9.5], "new", body_name)?;
            block(s, [0.0, -13.0, 4.0], [len, 13.0, out], "join", None)
        }
        Hardware::Track { len, top } => {
            let (half, wall) = (TRACK.0 / 2.0, TRACK.1);
            let high = if top { TRACK.2 } else { TRACK.3 };
            block(s, [0.0, -half, 0.0], [len, half, high], "new", body_name)?;
            // The top track is two channels between three walls; the bottom one, two low rails in
            // the middle of those channels.
            let mut cut = |from: f64, to: f64| block(s, [-1.0, from, wall], [len + 1.0, to, high + 1.0], "cut", None);
            if top {
                cut(wall - half, -wall / 2.0)?;
                cut(wall / 2.0, half - wall)
            } else {
                let (rail, side) = ((half - wall / 2.0) / 2.0, 1.5);
                cut(-half - 1.0, -rail - side)?;
                cut(side - rail, rail - side)?;
                cut(rail + side, half + 1.0)
            }
        }
        Hardware::Bracket { leg } => {
            let (wide, thick, hole) = BRACKET;
            block(s, [0.0, -wide / 2.0, 0.0], [leg, wide / 2.0, leg], "new", body_name)?;
            block(s, [thick, -wide / 2.0 - 1.0, thick], [leg + 1.0, wide / 2.0 + 1.0, leg + 1.0], "cut", None)?;
            // A leg of 40 mm or more has two screws.
            let at: &[f64] = if leg < 40.0 { &[0.6] } else { &[0.4, 0.8] };
            for at in at.iter().map(|share| share * leg) {
                for (base, axis) in [([at, 0.0, -1.0], [0, 0, 1]), ([-1.0, 0.0, at], [1, 0, 0])] {
                    let hole = json!({"diameter": format!("{hole} mm"), "height": format!("{} mm", thick + 2.0), "base": base, "axis": axis, "operation": "cut"});
                    run(s, "solid.cylinder", hole)?;
                }
            }
            Ok(())
        }
        Hardware::Handle { spacing } => {
            let (d, out) = HANDLE;
            let (axis, reach) = (out - d / 2.0, spacing / 2.0 + 20.0);
            let mut bar = json!({"diameter": format!("{d} mm"), "height": format!("{} mm", 2.0 * reach), "base": [-reach, 0.0, axis], "axis": [1, 0, 0],
                "operation": "new"});
            if let Some(name) = body_name {
                bar["body_name"] = json!(name);
            }
            run(s, "solid.cylinder", bar)?;
            for at in [-spacing / 2.0, spacing / 2.0] {
                let post =
                    json!({"diameter": "10 mm", "height": format!("{axis} mm"), "base": [at, 0.0, 0.0], "axis": [0, 0, 1], "operation": "join"});
                run(s, "solid.cylinder", post)?;
            }
            Ok(())
        }
        Hardware::Knob { d } => {
            let (r, h) = (d / 2.0, knob_height(d));
            let outline = [(0.0, 0.0), (0.6 * r, 0.0), (0.45 * r, 0.45 * h), (r, 0.65 * h), (r, 0.9 * h), (0.85 * r, h), (0.0, h)];
            revolve(s, &outline, "new", body_name)
        }
        Hardware::ShelfPin => {
            let outline = [(0.0, -8.0), (2.5, -8.0), (2.5, 0.0), (4.5, 0.0), (4.5, 1.5), (3.0, 1.5), (3.0, 9.0), (0.0, 9.0)];
            revolve(s, &outline, "new", body_name)
        }
        Hardware::Latch => {
            let (barrel, deep, tip, out) = (LATCH.0 / 2.0, LATCH.1, LATCH.2 / 2.0, LATCH.3);
            revolve(s, &[(0.0, -deep), (barrel, -deep), (barrel, 0.0), (tip, 0.0), (tip, out), (0.0, out)], "new", body_name)
        }
        Hardware::Cam => {
            revolve(s, &[(0.0, -CAM), (7.5, -CAM), (7.5, 0.0), (0.0, 0.0)], "new", body_name)?;
            // The slot a screwdriver turns it by.
            block(s, [-5.0, -0.8, -2.0], [5.0, 0.8, 0.5], "cut", None)
        }
        Hardware::Stand { h } => {
            let outline = [(0.0, -h), (22.0, -h), (22.0, 15.0 - h), (15.0, 15.0 - h), (15.0, -5.0), (30.0, -5.0), (30.0, 0.0), (0.0, 0.0)];
            revolve(s, &outline, "new", body_name)
        }
        Hardware::Castor { d } => {
            // The wheel, its fork and the plate under the furniture.
            let (r, h, wide) = (d / 2.0, castor_height(d), 0.4 * d);
            block(s, [-r, -r, -3.0], [r, r, 0.0], "new", body_name)?;
            let wheel = json!({"diameter": format!("{d} mm"), "height": format!("{wide} mm"), "base": [0.25 * d, -wide / 2.0, r - h], "axis": [0, 1, 0],
                "operation": "join"});
            for side in [-1.0, 1.0] {
                // Half a millimetre into the wheel, so that the two are one body.
                let (a, b) = (side * (wide / 2.0 - 0.5), side * (wide / 2.0 + 2.5));
                block(s, [-0.05 * d, a.min(b), r - h - 0.1 * d], [0.45 * d, a.max(b), -2.0], "join", None)?;
            }
            cyl(s, 0.35 * d, r - h + 0.55 * d, -2.0, "join")?;
            run(s, "solid.cylinder", wheel)?;
            Ok(())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use solidcraft_geom::MeshGeom;

    use super::*;

    /// Every size builds one closed body of the size its row says, bought and no part to saw.
    #[test]
    fn furniture_hardware_is_one_body_of_its_size() {
        for (family, ..) in FAMILIES {
            for row in rows(family) {
                let size = row["size"].as_str().unwrap();
                let mut s = Session::default();
                let made = s.execute("parts.insert", &json!({"family": family, "size": size})).unwrap_or_else(|e| panic!("{family} {size}: {e}"));
                assert!(made["name"].as_str().unwrap().starts_with(label(family).unwrap()), "{made}");
                let bodies = s.model.state().bodies.clone();
                assert_eq!(bodies.len(), 1, "{family} {size}");
                let b = bodies[0].mesh().bounds();
                let sides = [b.max.x - b.min.x, b.max.y - b.min.y, b.max.z - b.min.z];
                let near = |a: f64, b: f64| (a - b).abs() < 0.1;
                match family {
                    "door_track_top" | "door_track_bottom" => {
                        let high = row["height"].as_f64().unwrap();
                        assert!(near(sides[0], 2000.0) && near(sides[1], 45.0) && near(sides[2], high) && near(b.min.z, 0.0), "{family}: {sides:?}")
                    }
                    "confirmat_screw" => {
                        let head = row["head_diameter"].as_f64().unwrap();
                        assert!(near(sides[0], head) && near(b.min.z, -50.0) && near(b.max.z, 0.0), "{size}: {sides:?}")
                    }
                    "corner_bracket" => {
                        let leg = size.parse::<f64>().unwrap();
                        assert!(near(sides[0], leg) && near(sides[1], 16.0) && near(sides[2], leg), "{sides:?}");
                        let made = bodies[0].mesh().mass_properties().unwrap().volume;
                        let volume = 16.0 * (4.0 * leg - 4.0) - if leg < 40.0 { 2.0 } else { 4.0 } * std::f64::consts::PI * 2.25 * 2.25 * 2.0;
                        assert!((made - volume).abs() < 0.02 * volume, "{leg}: {made}");
                    }
                    "push_latch" => assert!(near(sides[0], 10.0) && near(b.min.z, -50.0) && near(b.max.z, 3.0), "{sides:?}"),
                    "drawer_slide" | "drawer_slide_push" => {
                        assert!(near(sides[0], 450.0) && near(sides[1], 45.0) && near(sides[2], 12.7), "{sides:?}")
                    }
                    "bar_handle" => assert!(near(sides[0], row["hole_spacing"].as_f64().unwrap() + 40.0) && near(b.min.z, 0.0), "{sides:?}"),
                    "furniture_foot" | "castor" => {
                        assert!(near(sides[2], row["height"].as_f64().unwrap()) && near(b.max.z, 0.0), "{family}: {sides:?}")
                    }
                    "knob" => assert!(near(sides[0], row["outer"].as_f64().unwrap()) && near(b.min.z, 0.0), "{sides:?}"),
                    _ => {}
                }
                assert!(crate::cmd::inspect::encloses_volume(&bodies[0].body), "{family} {size}");
                let list = s.execute("assembly.cut_list", &json!({})).unwrap();
                assert_eq!((list["parts"].as_array().unwrap().len(), &list["hardware"][0]["count"]), (0, &json!(1)), "{family}: {list}");
            }
        }
    }

    /// A hinge's plate lies on the side the door covers as far as its family says.
    #[test]
    fn a_cup_hinge_s_plate_lies_on_the_cupboard_s_side() {
        for (family, low) in [("cup_hinge_full", -17.5), ("cup_hinge_half", -17.5), ("cup_hinge_inset", -24.5)] {
            let mut s = Session::default();
            s.execute("parts.insert", &json!({"family": family, "size": "35"})).unwrap();
            let b = s.model.state().bodies[0].mesh().bounds();
            assert!((b.min.x - low).abs() < 0.1 && (b.min.z + CUP.1).abs() < 0.1, "{family}: {b:?}");
        }
        assert!(Session::default().execute("parts.insert", &json!({"family": "knob", "size": "31"})).is_err());
        let r = Session::default().execute("parts.insert", &json!({"family": "drawer_slide", "size": "45", "length": 350})).unwrap();
        assert_eq!(r["name"], "Drawer Slide 45x350");
        // A track is cut to the cupboard, longer than two meters too, and changed later.
        let mut s = Session::default();
        let track = s.execute("parts.insert", &json!({"family": "door_track_top", "size": "45", "length": 2764})).unwrap();
        assert_eq!(track["name"], "Door Track Top 45x2764");
        s.execute("parts.resize", &json!({"component": track["component"], "length": 1800})).unwrap();
        let b = s.model.state().bodies[0].mesh().bounds();
        assert!((b.max.x - b.min.x - 1800.0).abs() < 0.1, "{b:?}");
        let screw = json!({"family": "confirmat_screw", "size": "7", "length": 70});
        assert_eq!(Session::default().execute("parts.insert", &screw).unwrap()["name"], "Confirmat Screw 7x70");
        assert!(Session::default().execute("parts.insert", &json!({"family": "confirmat_screw", "size": "7", "length": 5})).is_err());
    }
}
