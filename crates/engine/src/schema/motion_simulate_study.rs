//! Contract and result types for `motion.simulate_study` (`cmd/motion_simulate_study.rs`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::schema::motion_simulate::{DriveParam, ForceParam, SimulatedContact};

/// Simulate the assembly under gravity and keep the motion as a motion study, which plays, exports
/// and is edited like any other.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct SimulateStudyParams {
    /// Simulated time, s (> 0; at most 9999 steps of the study).
    pub duration: f64,
    /// The study's name (default: the next free "Motion Study").
    pub name: Option<String>,
    /// Steps of the study for each simulated second, 1 to 240 (default 24, which the Motion Study
    /// window plays in real time at 1×).
    pub fps: Option<f64>,
    /// Gravity, mm/s² (default [0, 0, −9806.65]: standard gravity along −Z).
    pub gravity: Option<[f64; 3]>,
    /// Imposed motions, as `motion.simulate` takes them.
    pub drives: Option<Vec<DriveParam>>,
    /// Motors, springs and loads, as `motion.simulate` takes them.
    pub forces: Option<Vec<ForceParam>>,
    /// Apply the damping of `joint.dynamics` (default false).
    pub use_joint_dynamics: Option<bool>,
    /// Keep the parts from passing through each other, as `motion.simulate` does (default false).
    /// Parts that nothing holds to the ground are then kept in the study too.
    pub contact: Option<bool>,
    /// How much the parts bounce, 0 to 1, as `motion.simulate` takes it (default 0).
    pub bounce: Option<f64>,
    /// The friction coefficient between the parts, 0 to 10, as `motion.simulate` takes it (default 0).
    pub friction: Option<f64>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// What `motion.simulate_study` returns: the study made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SimulatedStudy {
    /// The study's id.
    pub study: u64,
    pub name: String,
    pub steps: u32,
    /// How many joint values it keys: the ones the others follow from.
    pub keys: usize,
    /// How many parts that no joint holds to the ground it moves (with `contact`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub loose_parts: usize,
    /// What the contact between the parts did (with `contact`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<SimulatedContact>,
    /// How far the study's joint values are from the simulation's at most, at the steps compared
    /// (degrees or mm).
    pub max_difference: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
