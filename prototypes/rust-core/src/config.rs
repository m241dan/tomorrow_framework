//! The graph config, in the shape the design docs use.
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "one")]
    pub worker_threads: usize,
    #[serde(default = "five_seconds")]
    pub shutdown_timeout_ms: u64,
    pub time: Option<Time>,
    pub channels: Vec<Channel>,
    pub modules: Vec<Module>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub name: String,
    pub size: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub config: Option<Box<RawValue>>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub outputs: BTreeMap<u32, Vec<String>>,
    pub thread: Option<usize>,
}
/// Only `operations` mode, which runs simulated time as fast as possible.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Time {
    pub mode: Mode,
    #[serde(default = "thousand")]
    pub rate_hz: u64,
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Operations,
}

fn one() -> usize {
    1
}
fn five_seconds() -> u64 {
    5000
}
fn thousand() -> u64 {
    1000
}
