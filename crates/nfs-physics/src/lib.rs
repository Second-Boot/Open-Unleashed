//! Vehicle simulation and collision.
//!
//! `vehicle` reproduces the original car model recovered in `RE/notes/physics.md` (32 Hz force
//! step, 64 Hz integration, angles in turns, torque curve at 500 rpm spacing, converted gear
//! ratios, drag/brake/load-transfer/tyre/friction-circle laws). `collision` is a native
//! triangle grid used for the ground query the original performs through its own track structures.
pub mod collision;
pub mod comm;
pub mod lcg;
pub mod force_feedback;
pub mod hull;
pub mod props;
pub mod quadtree;
pub mod smackable;
pub mod specs;
pub mod track_tree;
pub mod vehicle;
pub mod walls;
/// The x87 idioms of the physics step (the list is in the module), shared with the AI drive of `nfs-game`.
pub mod x87;
pub mod x87mat;
