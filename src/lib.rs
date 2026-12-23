//! Prepare and run one completion without depending on a terminal or a config file.
//!
//! ```
//! # fn main() -> anyhow::Result<()> {
//! let config = ciro::Config::parse(include_str!("../res/config.yaml"))?;
//! let request = config.prepare(None, "source code".into(), "Review this code")?;
//! let estimate = request.estimate()?;
//! estimate.check()?;
//! # Ok(()) }
//! ```

mod config;
mod limits;
mod request;
#[cfg(test)]
mod schema;

pub mod report;

pub use config::Config;
pub use limits::{Estimate, Limits};
pub use request::{Error, Request, Selection, Stats, Target, Usage};
