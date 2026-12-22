//! Prepare and run one completion without depending on a terminal or a config file.
//!
//! ```
//! # fn main() -> anyhow::Result<()> {
//! let config = ciro::Config::parse(include_str!("../examples/subq.yaml"))?;
//! let request = config.prepare("brief", Some("review"), "source code".into(), "")?;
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
