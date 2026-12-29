#![doc = include_str!("../docs/core-overview.md")]
pub mod administration;
pub mod ai;
pub mod api_keys;
pub mod assignment;
pub mod classroom;
pub mod contest_rating;
pub mod feedback;
pub mod ide;
pub mod identity;
pub use codenexus_judging as judging;
pub mod progression;
pub mod roster;
pub mod runtime;
pub use codenexus_analysis::similarity;
pub mod uoj;
