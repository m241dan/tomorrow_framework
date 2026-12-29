//! Rust modules. The handlers are plain structs with plain methods.
use crate::{
    handler_module,
    module::{Emitter, InPlace, Own, Registry, Source, source_module},
    outputs,
    types::{Reading, ReadingRef, Sample},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoConfig {}

pub struct SampleOut {
    pub sample: Sample,
}
outputs!(SampleOut { sample: Sample => 1 });

pub struct Relay;
impl Relay {
    pub fn new(_: NoConfig) -> Result<Self, String> {
        Ok(Relay)
    }
    pub fn on_sample(&mut self, s: Sample) -> SampleOut {
        SampleOut {
            sample: Sample {
                seq: s.seq,
                value: s.value + 1.0,
            },
        }
    }
}

pub struct Flaky;
impl Flaky {
    pub fn new(_: NoConfig) -> Result<Self, String> {
        Ok(Flaky)
    }
    pub fn on_sample(&mut self, s: Sample) -> Result<SampleOut, String> {
        match s.seq % 6 {
            2 => Err(format!("seq {}", s.seq)),
            5 => panic!("seq"),
            _ => Ok(SampleOut { sample: s }),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Until {
    pub until: u64,
}
pub struct StopOut {
    pub finished: Option<String>,
}
outputs!(StopOut { finished: [String] => 1 });

/// Messages that Rust sinks have handled, for the tests.
pub static HANDLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub struct Sink {
    until: u64,
    seen: u64,
    sum: f64,
}
impl Drop for Sink {
    fn drop(&mut self) {
        HANDLED.fetch_add(self.seen, std::sync::atomic::Ordering::SeqCst);
    }
}
impl Sink {
    pub fn new(c: Until) -> Result<Self, String> {
        Ok(Sink {
            until: c.until,
            seen: 0,
            sum: 0.0,
        })
    }
    fn count(&mut self, value: f64) -> StopOut {
        self.sum += value;
        self.seen += 1;
        StopOut {
            finished: (self.seen == self.until).then(|| format!("sum {}", self.sum)),
        }
    }
    pub fn on_sample(&mut self, s: Sample) -> StopOut {
        self.count(s.value)
    }
    pub fn on_reading(&mut self, r: Reading) -> StopOut {
        self.count(r.sensor.len() as f64 + r.values[r.values.len() - 1])
    }
    pub fn on_reading_ref(&mut self, r: ReadingRef<'_>) -> StopOut {
        self.count(r.sensor.len() as f64 + r.values[r.values.len() - 1])
    }
}

/// Mixes everything it gets, in order, into one number. Any change in order, value or time changes the result.
pub struct Digest {
    until: u64,
    seen: u64,
    hash: u64,
}
impl Digest {
    pub fn new(c: Until) -> Result<Self, String> {
        Ok(Digest {
            until: c.until,
            seen: 0,
            hash: 0xcbf29ce484222325,
        })
    }
    fn add(&mut self, port: u64, bits: u64) -> StopOut {
        for x in [port, bits] {
            self.hash = (self.hash ^ x).wrapping_mul(0x100000001b3).rotate_left(23);
        }
        self.seen += 1;
        StopOut {
            finished: (self.seen == self.until).then(|| format!("digest {:016x}", self.hash)),
        }
    }
    pub fn on_sample(&mut self, s: Sample) -> StopOut {
        self.add(1, s.seq ^ s.value.to_bits())
    }
    pub fn on_height(&mut self, h: f64) -> StopOut {
        self.add(2, h.to_bits())
    }
    pub fn on_tick(&mut self, n: u64) -> StopOut {
        self.add(3, n)
    }
}

/// Turns each tick into several samples, to fill up small channels.
pub struct Burst {
    n: u64,
}
impl Burst {
    pub fn new(_: NoConfig) -> Result<Self, String> {
        Ok(Burst { n: 0 })
    }
    pub fn on_tick(&mut self, tick: u64) -> SampleOut {
        self.n += 1;
        SampleOut {
            sample: Sample {
                seq: self.n,
                value: tick as f64 * 0.1,
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceConfig {
    #[serde(default)]
    pub count: u64,
    #[serde(default = "eight")]
    pub values: usize,
}
fn eight() -> usize {
    8
}

pub struct FastSource(SourceConfig);
impl Source for FastSource {
    type Out = SampleOut;
    type Config = SourceConfig;
    fn new(c: SourceConfig) -> Result<Self, String> {
        Ok(FastSource(c))
    }
    async fn run(self, cx: Emitter<SampleOut>) {
        let mut i = 1;
        while self.0.count == 0 || i <= self.0.count {
            if cx
                .emit(SampleOut {
                    sample: Sample {
                        seq: i,
                        value: i as f64,
                    },
                })
                .await
                .is_err()
            {
                return;
            }
            i += 1;
        }
    }
}
pub struct ReadingOut {
    pub reading: Reading,
}
outputs!(ReadingOut { reading: Reading => 1 });
pub struct ReadingSource(SourceConfig);
impl Source for ReadingSource {
    type Out = ReadingOut;
    type Config = SourceConfig;
    fn new(c: SourceConfig) -> Result<Self, String> {
        Ok(ReadingSource(c))
    }
    async fn run(self, cx: Emitter<ReadingOut>) {
        let mut i = 1;
        while self.0.count == 0 || i <= self.0.count {
            let reading = Reading {
                seq: i,
                sensor: "temperature/outside/north".to_owned(),
                values: vec![(i % 10) as f64; self.0.values],
            };
            if cx.emit(ReadingOut { reading }).await.is_err() {
                return;
            }
            i += 1;
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Period {
    pub period_ms: f64,
}
pub struct TickOut {
    pub tick: u64,
}
outputs!(TickOut { tick: u64 => 1 });
pub struct Timer(i64);
impl Source for Timer {
    type Out = TickOut;
    type Config = Period;
    fn new(c: Period) -> Result<Self, String> {
        if c.period_ms > 0.0 {
            Ok(Timer((c.period_ms * 1e6) as i64))
        } else {
            Err("/period_ms: must be above 0".into())
        }
    }
    async fn run(self, cx: Emitter<TickOut>) {
        let start = cx.now();
        for n in 1.. {
            if !cx.sleep_until(start + n * self.0).await || cx.emit(TickOut { tick: n as u64 }).await.is_err() {
                return;
            }
        }
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    r.add(
        "rust.relay",
        handler_module!(Relay, NoConfig, [on_sample: Own<Sample> => SampleOut]),
    )?;
    r.add(
        "rust.flaky",
        handler_module!(Flaky, NoConfig, [on_sample: Own<Sample> => SampleOut]),
    )?;
    r.add(
        "rust.sink",
        handler_module!(Sink, Until, [on_sample: Own<Sample> => StopOut]),
    )?;
    r.add(
        "rust.reading_sink",
        handler_module!(Sink, Until, [on_reading: Own<Reading> => StopOut]),
    )?;
    r.add(
        "rust.reading_view_sink",
        handler_module!(Sink, Until, [on_reading_ref: InPlace<Reading> => StopOut]),
    )?;
    r.add(
        "rust.burst",
        handler_module!(Burst, NoConfig, [on_tick: Own<u64> => SampleOut]),
    )?;
    r.add(
        "rust.digest",
        handler_module!(Digest, Until,
        [on_sample: Own<Sample> => StopOut, on_height: Own<f64> => StopOut, on_tick: Own<u64> => StopOut]),
    )?;
    r.add("rust.source", source_module::<FastSource>())?;
    r.add("rust.reading_source", source_module::<ReadingSource>())?;
    r.add("rust.timer", source_module::<Timer>())
}
