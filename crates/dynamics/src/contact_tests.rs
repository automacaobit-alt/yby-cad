//! Contact between shapes, against results worked out by hand: where and when a falling body
//! lands, what rests stays, momentum in a blow, bodies pushed by others and by drives, and pairs
//! that can't be kept apart.

use cad_geom::det::DetMath;
use solidcraft_geom::Vec3Geom;
use solidcraft_kernel_api::Vec3;

use crate::*;

const G: f64 = STANDARD_GRAVITY;

fn ok<T>(r: Result<T>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("simulation failed: {e}"),
    }
}

/// A box of `size` about `centre` (in the body's axes, or the world's).
fn block(body: Option<usize>, centre: Vec3, size: Vec3) -> ContactShape {
    let half = size * 0.5;
    let positions = (0..8u8)
        .map(|c| {
            let side = |bit: u8, h: f64| if c & bit != 0 { h } else { -h };
            centre + Vec3::new(side(1, half.x), side(2, half.y), side(4, half.z))
        })
        .collect();
    let quads: [[u32; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    ContactShape { body, positions, triangles: quads.iter().flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]]).collect() }
}

/// A box-shaped body of `mass` at rest.
fn brick(mass: f64, size: Vec3, position: Vec3) -> Body {
    let i = |p: f64, q: f64| mass * (p * p + q * q) / 12.0;
    Body::at_rest(mass, Vec3::new(i(size.y, size.z), i(size.x, size.z), i(size.x, size.y)), position)
}

fn cube(e: f64) -> Vec3 {
    Vec3::new(e, e, e)
}

/// A floor whose top is at z = 0.
fn floor() -> ContactShape {
    block(None, Vec3::new(0.0, 0.0, -10.0), Vec3::new(1000.0, 1000.0, 20.0))
}

fn falling(bodies: Vec<Body>) -> Model {
    Model { bodies, gravity: Vec3::new(0.0, 0.0, -G), ..Model::default() }
}

/// Every pair of the shapes.
fn all(shapes: Vec<ContactShape>) -> Contacts {
    let n = shapes.len();
    let pairs = (0..n).flat_map(|a| (a + 1..n).map(move |b| ContactPair { a, b, joined: false })).collect();
    Contacts { shapes, pairs, ..Contacts::default() }
}

fn energy(s: &Sample) -> f64 {
    s.energy.kinetic + s.energy.gravity + s.energy.dissipated - s.energy.input
}

#[test]
fn a_dropped_box_lands_and_rests_on_the_floor() {
    let model = falling(vec![brick(1.0, cube(20.0), Vec3::new(3.0, 4.0, 60.0))]);
    let contacts = all(vec![floor(), block(Some(0), Vec3::ZERO, cube(20.0))]);
    let (run, report) = ok(simulate_with_contacts(&model, &Settings::rk4(0.5, 1e-3, 0.01), &contacts));
    // It falls 50 mm.
    let lands = (2.0 * 50.0 / G).sqrt();
    let touch = report.touches[0];
    assert!((touch.time - lands).abs() < 2e-3 && (touch.speed - G * lands).abs() < 15.0, "{touch:?}, at {lands}");
    let first = energy(&run.samples[0]);
    for s in &run.samples {
        let b = &s.bodies[0];
        assert!(b.position.z > 10.0 - 1e-3, "t {}: {:?}", s.time, b.position);
        if s.time > lands + 2e-3 {
            assert!((b.position - Vec3::new(3.0, 4.0, 10.0)).len() < 1e-3, "t {}: {:?}", s.time, b.position);
            assert!(b.velocity.len() < 1e-3 && b.angular_velocity.len() < 1e-6, "t {}: {b:?}", s.time);
        }
        // What the fall gave is dissipated: nothing comes from nowhere.
        assert!((energy(s) - first).abs() < 0.01 * G * 50.0, "t {}: {} of {first}", s.time, energy(s));
    }
    assert_eq!((report.unresolved, report.waited), (0, 0.0));
}

#[test]
fn a_tilted_box_falls_over_onto_its_face() {
    let mut body = brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 30.0));
    body.orientation = Quat::from_axis_angle(Vec3::Y, 0.3).compose(Quat::from_axis_angle(Vec3::X, 0.2));
    let contacts = all(vec![floor(), block(Some(0), Vec3::ZERO, cube(20.0))]);
    let (run, report) = ok(simulate_with_contacts(&falling(vec![body]), &Settings::rk4(1.0, 1e-3, 0.01), &contacts));
    let last = run.samples.last().unwrap();
    assert!((last.bodies[0].position.z - 10.0).abs() < 0.01, "{:?}", last.bodies[0]);
    assert!(last.energy.kinetic < 1.0, "{:?}", last.energy);
    let first = energy(&run.samples[0]);
    assert!(run.samples.iter().all(|s| s.energy.kinetic + s.energy.gravity <= first * (1.0 + 1e-6)), "energy from nowhere");
    assert_eq!(report.unresolved, 0);
}

#[test]
fn boxes_stacked_stay_stacked() {
    let bodies = (0..3).map(|i| brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 10.0 + 20.0 * f64::from(i)))).collect();
    let mut shapes = vec![floor()];
    shapes.extend((0..3).map(|i| block(Some(i), Vec3::ZERO, cube(20.0))));
    let (run, report) = ok(simulate_with_contacts(&falling(bodies), &Settings::rk4(0.5, 1e-3, 0.05), &all(shapes)));
    for (i, b) in run.samples.last().unwrap().bodies.iter().enumerate() {
        assert!((b.position - Vec3::new(0.0, 0.0, 10.0 + 20.0 * i as f64)).len() < 0.01, "{i}: {:?}", b.position);
    }
    assert_eq!((report.unresolved, report.skipped.len()), (0, 0));
}

/// Two bars laid across each other touch by no corner: only their edges cross over the faces.
#[test]
fn a_bar_lands_across_another() {
    let size = Vec3::new(100.0, 10.0, 10.0);
    let model = falling(vec![brick(1.0, size, Vec3::new(0.0, 0.0, 20.0))]);
    let contacts = all(vec![block(None, Vec3::ZERO, Vec3::new(10.0, 100.0, 10.0)), block(Some(0), Vec3::ZERO, size)]);
    let (run, _) = ok(simulate_with_contacts(&model, &Settings::rk4(0.3, 1e-3, 0.05), &contacts));
    let last = &run.samples.last().unwrap().bodies[0];
    assert!((last.position - Vec3::new(0.0, 0.0, 10.0)).len() < 0.01, "{last:?}");
}

/// Without a bounce, a body that runs into another at rest goes on with it, sharing its momentum.
#[test]
fn a_blow_keeps_the_momentum() {
    let mut runner = brick(2.0, cube(20.0), Vec3::new(-50.0, 0.0, 0.0));
    runner.velocity = Vec3::new(300.0, 0.0, 0.0);
    let model = Model { bodies: vec![runner, brick(1.0, cube(20.0), Vec3::ZERO)], ..Model::default() };
    let contacts = all(vec![block(Some(0), Vec3::ZERO, cube(20.0)), block(Some(1), Vec3::ZERO, cube(20.0))]);
    let (run, report) = ok(simulate_with_contacts(&model, &Settings::rk4(0.3, 1e-3, 0.01), &contacts));
    let last = run.samples.last().unwrap();
    for b in &last.bodies {
        assert!((b.velocity - Vec3::new(200.0, 0.0, 0.0)).len() < 1e-3 && b.angular_velocity.len() < 1e-6, "{b:?}");
    }
    assert!((report.touches[0].time - 0.1).abs() < 2e-3 && (report.touches[0].speed - 300.0).abs() < 1e-6, "{report:?}");
    // ½·2·300² = 90000 before, ½·3·200² = 60000 after.
    assert!((last.energy.dissipated - 30000.0).abs() < 1.0, "{:?}", last.energy);
}

/// A step of a fast body is longer than the plate it meets is thick.
#[test]
fn a_fast_body_does_not_pass_a_thin_plate() {
    let mut body = brick(1.0, cube(4.0), Vec3::new(1.0, 2.0, 57.3));
    body.velocity = Vec3::new(3000.0, 1000.0, -20_000.0);
    let plate = block(None, Vec3::new(0.0, 0.0, -0.5), Vec3::new(200.0, 200.0, 1.0));
    let model = Model { bodies: vec![body], ..Model::default() };
    let contacts = all(vec![plate, block(Some(0), Vec3::ZERO, cube(4.0))]);
    let (run, report) = ok(simulate_with_contacts(&model, &Settings::rk4(0.01, 1e-3, 1e-3), &contacts));
    let last = &run.samples.last().unwrap().bodies[0];
    assert!((last.position.z - 2.0).abs() < 0.01 && last.velocity.z.abs() < 1e-3, "{last:?}");
    assert!((last.velocity.x - 3000.0).abs() < 1e-3, "nothing slows it along the plate: {last:?}");
    assert_eq!(report.touches.len(), 1);
}

/// An arm hinged at the origin about Y, `len` long along +X and 10 mm square.
fn arm(len: f64) -> (Body, Joint, ContactShape) {
    let size = Vec3::new(len, 10.0, 10.0);
    let joint = Joint {
        kind: JointKind::Revolute,
        a: Marker::ground(Vec3::ZERO, Vec3::Y, Vec3::X),
        b: Marker::new(Some(0), Vec3::new(-0.5 * len, 0.0, 0.0), Vec3::Y, Vec3::X),
    };
    (brick(1.0, size, Vec3::new(0.5 * len, 0.0, 0.0)), joint, block(Some(0), Vec3::ZERO, size))
}

/// A block whose top is 40 mm under the hinge's height: its far edge, 80 mm out, stops the arm's
/// underside before the near one does.
fn stopper() -> ContactShape {
    block(None, Vec3::new(70.0, 0.0, -60.0), Vec3::new(20.0, 40.0, 40.0))
}

/// The turn at which the arm's underside, 5 mm under its axis, meets the stopper's far edge.
fn meets() -> f64 {
    let (x, z): (f64, f64) = (80.0, 40.0);
    z.det_atan2(x) - (5.0 / (x * x + z * z).sqrt()).det_asin()
}

#[test]
fn a_hinged_arm_falls_onto_a_block_and_stays() {
    let (body, joint, shape) = arm(100.0);
    let mut model = falling(vec![body]);
    model.joints.push(joint);
    let (run, report) = ok(simulate_with_contacts(&model, &Settings::rk4(1.0, 1e-3, 0.01), &all(vec![stopper(), shape])));
    let angle = |s: &Sample| s.joints[0].values[0];
    let most = run.samples.iter().map(angle).fold(0.0, f64::max);
    assert!((angle(run.samples.last().unwrap()) - meets()).abs() < 1e-4 && most < meets() + 1e-4, "{most} of {}", meets());
    assert!(run.stats.max_constraint_error < 1e-4, "{:?}", run.stats);
    assert_eq!((report.touches.len(), report.unresolved), (1, 0));
    // Without the contact it swings through.
    let through = ok(simulate(&model, &Settings::rk4(1.0, 1e-3, 0.01)));
    assert!(through.samples.iter().map(angle).fold(0.0, f64::max) > 2.0);
}

/// A drive that pushes into something fixed waits there; once its way goes back it goes with it.
#[test]
fn a_drive_waits_at_a_block() {
    let (body, joint, shape) = arm(100.0);
    let model = Model {
        bodies: vec![body],
        joints: vec![joint],
        drives: vec![Drive { at: Coord::new(0, 0), motion: Profile::Linear { value: 0.0, rate: 2.0 } }],
        ..Model::default()
    };
    let (run, report) = ok(simulate_with_contacts(&model, &Settings::rk4(1.0, 1e-3, 0.01), &all(vec![stopper(), shape])));
    let angle = run.samples.last().unwrap().joints[0].values[0];
    // To within a sixty-fourth of a step's turn.
    assert!((angle - meets()).abs() < 1e-3, "{angle} of {}", meets());
    assert!((report.waited - (1.0 - meets() / 2.0)).abs() < 5e-3, "{report:?}");
    assert_eq!(report.unresolved, 0);
}

#[test]
fn a_driven_slide_pushes_a_loose_box_along_the_floor() {
    let e = 20.0;
    let slide = Joint {
        kind: JointKind::Slider,
        a: Marker::ground(Vec3::new(0.0, 0.0, 15.0), Vec3::X, Vec3::Y),
        b: Marker::new(Some(0), Vec3::ZERO, Vec3::X, Vec3::Y),
    };
    let mut model = falling(vec![brick(1.0, cube(e), Vec3::new(0.0, 0.0, 15.0)), brick(0.1, cube(e), Vec3::new(40.0, 0.0, 10.0))]);
    model.joints.push(slide);
    model.drives.push(Drive { at: Coord::new(0, 0), motion: Profile::Linear { value: 0.0, rate: 100.0 } });
    let contacts = all(vec![floor(), block(Some(0), Vec3::ZERO, cube(e)), block(Some(1), Vec3::ZERO, cube(e))]);
    let (run, report) = ok(simulate_with_contacts(&model, &Settings::rk4(1.0, 1e-3, 0.01), &contacts));
    let last = run.samples.last().unwrap();
    assert!((last.bodies[0].position.x - 100.0).abs() < 1e-3, "{last:?}");
    assert!((last.bodies[1].position - Vec3::new(120.0, 0.0, 10.0)).len() < 0.02, "{:?}", last.bodies[1]);
    assert_eq!((report.waited, report.unresolved), (0.0, 0));
}

/// A joint value at its limit stays there when another body leans on it.
#[test]
fn a_push_does_not_move_a_joint_past_its_limit() {
    let (body, joint, shape) = arm(100.0);
    let mut model = falling(vec![body, brick(5.0, cube(20.0), Vec3::new(80.0, 0.0, 60.0))]);
    model.joints.push(joint);
    model.stops.push(Stop { at: Coord::new(0, 0), lower: 0.0, upper: 0.0 });
    let (run, report) =
        ok(simulate_with_contacts(&model, &Settings::rk4(0.5, 1e-3, 0.01), &all(vec![shape, block(Some(1), Vec3::ZERO, cube(20.0))])));
    let last = run.samples.last().unwrap();
    assert!(last.joints[0].values[0].abs() < 1e-5, "{:?}", last.joints);
    assert!((last.bodies[1].position - Vec3::new(80.0, 0.0, 15.0)).len() < 0.01, "{:?}", last.bodies[1]);
    assert_eq!(report.unresolved, 0);
}

#[test]
fn pairs_that_start_in_each_other_or_joined_and_touching_are_left_out() {
    let model = falling(vec![brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 9.0)), brick(1.0, cube(20.0), Vec3::new(200.0, 0.0, 10.0))]);
    let mut contacts = all(vec![floor(), block(Some(0), Vec3::ZERO, cube(20.0)), block(Some(1), Vec3::ZERO, cube(20.0))]);
    contacts.pairs[1].joined = true;
    let settings = Settings::rk4(0.05, 1e-3, 0.01);
    let (_, report) = ok(simulate_with_contacts(&model, &settings, &contacts));
    assert_eq!(report.skipped, vec![(0, Skipped::Overlapping), (1, Skipped::Joined)]);
    // Side by side with a common face is not in each other, however tall either is.
    let beside = all(vec![block(None, Vec3::new(-10.0, 0.0, 0.0), cube(20.0)), block(Some(0), Vec3::ZERO, Vec3::new(20.0, 20.0, 60.0))]);
    let model = Model { bodies: vec![brick(1.0, Vec3::new(20.0, 20.0, 60.0), Vec3::new(10.0, 0.0, 0.0))], ..Model::default() };
    assert_eq!(ok(simulate_with_contacts(&model, &settings, &beside)).1.skipped, vec![]);
    // The same box twice in one place, and a small one inside a large one.
    for (size, at) in [(20.0, 0.0), (5.0, 1.0)] {
        let model = Model { bodies: vec![brick(1.0, cube(size), Vec3::new(at, 0.0, 0.0))], ..Model::default() };
        let inside = all(vec![block(None, Vec3::ZERO, cube(20.0)), block(Some(0), Vec3::ZERO, cube(size))]);
        assert_eq!(ok(simulate_with_contacts(&model, &settings, &inside)).1.skipped, vec![(0, Skipped::Overlapping)], "{size}");
    }
}

/// Shapes that never meet change nothing, to the bit.
#[test]
fn far_shapes_leave_the_motion_as_it_was() {
    let (body, joint, shape) = arm(100.0);
    let mut model = falling(vec![body]);
    model.joints.push(joint);
    let settings = Settings::rk4(0.5, 1e-3, 0.01);
    let far = all(vec![block(None, Vec3::new(0.0, 500.0, 0.0), cube(20.0)), shape]);
    assert_eq!(ok(simulate_with_contacts(&model, &settings, &far)).0, ok(simulate(&model, &settings)));
}

#[test]
fn hostile_shapes_are_refused_or_harmless() {
    let model = falling(vec![brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 10.0))]);
    let settings = Settings::rk4(0.01, 1e-3, 1e-3);
    let run = |shape: ContactShape, b: usize| {
        simulate_with_contacts(
            &model,
            &settings,
            &Contacts { shapes: vec![floor(), shape], pairs: vec![ContactPair { a: 0, b, joined: false }], ..Contacts::default() },
        )
    };
    let good = || block(Some(0), Vec3::ZERO, cube(20.0));
    assert!(run(good(), 1).is_ok());
    assert!(run(good(), 7).is_err(), "no such shape");
    assert!(run(ContactShape { body: Some(3), ..good() }, 1).is_err(), "no such body");
    assert!(run(ContactShape { triangles: vec![[0, 1, 99]], ..good() }, 1).is_err(), "no such position");
    let mut nan = good();
    nan.positions[2].x = f64::NAN;
    assert!(run(nan, 1).is_err(), "not a number");
    assert!(run(ContactShape { body: Some(0), ..ContactShape::default() }, 1).is_ok(), "nothing to meet");
    assert!(run(ContactShape { triangles: vec![[0, 0, 1], [1, 2, 1]], ..good() }, 1).is_ok(), "no area");
    let mut open = good();
    open.triangles.truncate(5);
    assert!(run(open, 1).is_ok(), "an open mesh");
}

/// A box that lands flat comes back up to the square of the share it bounces with, and rests at
/// last.
#[test]
fn a_dropped_box_bounces_lower_each_time_and_rests() {
    let model = falling(vec![brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 60.0))]);
    let contacts = Contacts { bounce: 0.5, ..all(vec![floor(), block(Some(0), Vec3::ZERO, cube(20.0))]) };
    let (run, report) = ok(simulate_with_contacts(&model, &Settings::rk4(1.0, 1e-3, 1e-3), &contacts));
    let heights: Vec<f64> = run.samples.iter().map(|s| s.bodies[0].position.z - 10.0).collect();
    let tops: Vec<f64> = heights.windows(3).filter(|w| w[1] > w[0] && w[1] >= w[2]).map(|w| w[1]).collect();
    // It falls 50 mm: a quarter of that, and a quarter again.
    assert!(tops.len() >= 2 && (tops[0] - 12.5).abs() < 0.3 && (tops[1] - 3.125).abs() < 0.2, "{tops:?}");
    let last = run.samples.last().unwrap();
    assert!(heights.last().unwrap().abs() < 1e-3 && last.bodies[0].velocity.len() < 1e-3, "{last:?}");
    assert!(heights.iter().all(|h| *h > -1e-3));
    let first = energy(&run.samples[0]);
    assert!(run.samples.iter().all(|s| s.energy.kinetic + s.energy.gravity <= first * (1.0 + 1e-3)), "energy from nowhere");
    assert_eq!(report.unresolved, 0);
}

/// A blow that loses nothing between two equal bodies hands all the speed on.
#[test]
fn a_full_bounce_hands_the_speed_on() {
    let mut runner = brick(1.0, cube(20.0), Vec3::new(-50.0, 0.0, 0.0));
    runner.velocity = Vec3::new(300.0, 0.0, 0.0);
    let model = Model { bodies: vec![runner, brick(1.0, cube(20.0), Vec3::ZERO)], ..Model::default() };
    let shapes = vec![block(Some(0), Vec3::ZERO, cube(20.0)), block(Some(1), Vec3::ZERO, cube(20.0))];
    let (run, _) = ok(simulate_with_contacts(&model, &Settings::rk4(0.3, 1e-3, 0.01), &Contacts { bounce: 1.0, friction: 0.4, ..all(shapes) }));
    let last = run.samples.last().unwrap();
    for (b, want) in last.bodies.iter().zip([0.0, 300.0]) {
        assert!((b.velocity - Vec3::new(want, 0.0, 0.0)).len() < 1e-3 && b.angular_velocity.len() < 1e-6, "{b:?}");
    }
    assert!(last.energy.dissipated.abs() < 1.0, "{:?}", last.energy);
}

/// On a slope of 30° a box with more friction than the slope's tangent stays where it is, for good;
/// with less it slides, held back by its friction.
#[test]
fn friction_holds_a_box_on_a_slope_or_slows_it() {
    let slope = 30.0_f64.to_radians();
    let gravity = Vec3::new(G * slope.det_sin(), 0.0, -G * slope.det_cos());
    let model = Model { bodies: vec![brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 10.0))], gravity, ..Model::default() };
    let slides = |friction: f64| {
        let contacts = Contacts { friction, ..all(vec![floor(), block(Some(0), Vec3::ZERO, cube(20.0))]) };
        ok(simulate_with_contacts(&model, &Settings::rk4(0.3, 1e-3, 0.05), &contacts)).0.samples.last().unwrap().bodies[0]
    };
    let held = slides(0.7);
    assert!((held.position - Vec3::new(0.0, 0.0, 10.0)).len() < 0.01 && held.velocity.len() < 0.01, "{held:?}");
    let slow = slides(0.3);
    let a = G * (slope.det_sin() - 0.3 * slope.det_cos());
    assert!((slow.velocity.x - a * 0.3).abs() < 0.005 * a * 0.3 && (slow.position.x - 0.5 * a * 0.09).abs() < 0.005 * a * 0.045, "{slow:?}");
    assert!(slow.velocity.y.abs() < 0.01 && slow.angular_velocity.len() < 1e-3, "{slow:?}");
}

/// Whichever way it goes along the floor, a box stops after `v²/2μg`.
#[test]
fn friction_stops_a_sliding_box() {
    for way in [Vec3::X, Vec3::new(0.6, 0.8, 0.0)] {
        let mut body = brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 10.0));
        body.velocity = way * 500.0;
        let contacts = Contacts { friction: 0.5, ..all(vec![floor(), block(Some(0), Vec3::ZERO, cube(20.0))]) };
        let (run, _) = ok(simulate_with_contacts(&falling(vec![body]), &Settings::rk4(0.3, 1e-3, 0.05), &contacts));
        let last = run.samples.last().unwrap();
        let far = 500.0 * 500.0 / (2.0 * 0.5 * G);
        assert!((last.bodies[0].position - (way * far + Vec3::new(0.0, 0.0, 10.0))).len() < 0.02 * far, "{far}: {:?}", last.bodies[0]);
        assert!(last.bodies[0].velocity.len() < 0.01, "{:?}", last.bodies[0]);
        // ½·1·500² are gone.
        assert!((last.energy.dissipated - 125_000.0).abs() < 1500.0, "{:?}", last.energy);
    }
}

/// Boxes that lean and tumble with friction and bounces gain no energy.
#[test]
fn a_tumbling_box_gains_no_energy() {
    let mut body = brick(1.0, Vec3::new(30.0, 20.0, 10.0), Vec3::new(0.0, 0.0, 50.0));
    body.orientation = Quat::from_axis_angle(Vec3::Y, 0.5).compose(Quat::from_axis_angle(Vec3::X, 0.4));
    body.velocity = Vec3::new(400.0, 100.0, 0.0);
    body.angular_velocity = Vec3::new(5.0, -20.0, 3.0);
    let contacts = Contacts { bounce: 0.6, friction: 0.5, ..all(vec![floor(), block(Some(0), Vec3::ZERO, Vec3::new(30.0, 20.0, 10.0))]) };
    let (run, report) = ok(simulate_with_contacts(&falling(vec![body]), &Settings::rk4(2.0, 1e-3, 0.01), &contacts));
    let held = |s: &Sample| s.energy.kinetic + s.energy.gravity;
    let first = held(&run.samples[0]);
    assert!(run.samples.iter().all(|s| held(s) <= first * (1.0 + 1e-3)), "energy from nowhere");
    let last = run.samples.last().unwrap();
    assert!(last.energy.kinetic < 1.0, "it lies still: {last:?}");
    assert_eq!(report.unresolved, 0);
}

#[test]
fn a_bounce_or_friction_out_of_range_is_refused() {
    let model = falling(vec![brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 10.0))]);
    let run = |bounce: f64, friction: f64| {
        let contacts = Contacts { bounce, friction, ..all(vec![floor(), block(Some(0), Vec3::ZERO, cube(20.0))]) };
        simulate_with_contacts(&model, &Settings::rk4(0.01, 1e-3, 1e-3), &contacts).is_ok()
    };
    assert!(run(1.0, MAX_FRICTION));
    for (bounce, friction) in [(-0.1, 0.0), (1.1, 0.0), (f64::NAN, 0.0), (0.0, -0.1), (0.0, 11.0), (0.0, f64::NAN), (0.0, f64::INFINITY)] {
        assert!(!run(bounce, friction), "{bounce} {friction}");
    }
}

#[test]
fn a_run_told_to_stop_gives_up() {
    let model = falling(vec![brick(1.0, cube(20.0), Vec3::new(0.0, 0.0, 60.0))]);
    let steps = std::cell::Cell::new(0);
    let stop = || {
        steps.set(steps.get() + 1);
        steps.get() > 5
    };
    let r = simulate_until(&model, &Settings::rk4(1.0, 1e-3, 0.1), None, &stop);
    assert!(matches!(r, Err(DynamicsError::Stopped)) && steps.get() == 6, "{r:?}");
}
