//! Compiles the browser's actual modules without pulling in Servo.
//! This harness is for profile and address regressions, not browser integration.
#[path = "../../src/address.rs"]
pub mod address;
#[path = "../../src/profile.rs"]
pub mod profile;
