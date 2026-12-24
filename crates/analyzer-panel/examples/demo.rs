//! Shows the panel with an invented instrument: `cargo run -p analyzer-panel --features http
//! --example demo`, then open http://127.0.0.1:8090.
//!
//! The gas follows a slow wave that crosses both thresholds, and the second channel is in failure.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use analyzer_panel::http::{Source, start};
use analyzer_panel::{
    AlarmLevel, Channel, Condition, Detail, History, Identity, Message, Panel, Text,
};

/// State of the invented instrument at an instant.
fn panel(time: u64) -> Panel {
    // From 0 to 90 ppm in about three quarters of an hour.
    let mut gas = Channel::new(1, "H2S", "ppm");
    let value = 45.0 - 45.0 * (time as f64 / 3000.0).cos();
    gas.value = Some(value);
    gas.activity = Text::new("Measuring", "Mesure en cours", "测量中");
    // Usual settings: the scale goes a little beyond the second threshold.
    (gas.high, gas.high_high, gas.full_scale) = (Some(50.0), Some(80.0), Some(100.0));
    // A real product uses `analyzer-alarms`, which has a hysteresis.
    gas.alarm = match value {
        v if v > 80.0 => AlarmLevel::HighHigh,
        v if v > 50.0 => AlarmLevel::High,
        _ => AlarmLevel::None,
    };
    // What only this principle has.
    gas.details = vec![Detail::new(
        Text::new("Remaining paper", "Papier restant", "剩余纸带"),
        "12.4",
        "m",
    )];
    // Another gas and another unit, to show that nothing is written for H2S.
    let mut faulty = Channel::new(2, "CO2", "%");
    // Kept by the product, and hidden by the panel.
    faulty.value = Some(12.0);
    // Two separate things: what it does, and why it has no value (the message below).
    faulty.activity = Text::new("Stopped", "Arrêtée", "已停止");
    // Given in any order: the panel puts the failure first.
    let messages = vec![
        Message {
            channel: Some(1),
            condition: Condition::MaintenanceRequired,
            code: "PAP1".into(),
            text: Text::new(
                "Paper almost finished: prepare a new roll",
                "Papier bientôt épuisé : préparez un rouleau",
                "纸带即将用完：请准备新纸卷",
            ),
        },
        Message {
            channel: Some(2),
            condition: Condition::Failure,
            code: "MES2".into(),
            // Short: this message has no action for the operator.
            text: Text::new("No signal", "Pas de signal", "无信号"),
        },
    ];
    // `site` becomes the title: it is what tells two identical analyzers apart.
    let identity = Identity {
        model: "Demonstration".into(),
        principle: Text::new("Paper tape", "Bande de papier", "纸带法"),
        serial: "0001".into(),
        site: "Unit 12".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    };
    let mut panel = Panel::new(identity, vec![gas, faulty], messages);
    // The instant is chosen, so that the same function also fills the trend.
    panel.time = time;
    panel
}

/// The product side: a trend filled in advance, and the state at each request.
/// Behind a lock, because each visitor has its own thread.
struct Demo(Mutex<History>);

impl Source for Demo {
    fn panel(&self) -> String {
        let now = Panel::new(Identity::default(), vec![], vec![]).time;
        // Computed at each request: this instrument has no state of its own.
        panel(now).to_json()
    }

    fn history(&self) -> String {
        self.0.lock().unwrap().to_json()
    }
}

fn main() -> std::io::Result<()> {
    let now = Panel::new(Identity::default(), vec![], vec![]).time;
    // Ten hours in advance: a real trend would take as long to appear.
    let mut history = History::default();
    // From the oldest: a trend only goes forward.
    for minute in (0..600).rev() {
        history.record(&panel(now - minute * 60));
    }
    // A real product sets it when the system asks it to end.
    let stop = Arc::new(AtomicBool::new(false));
    // Loopback by default: a demonstration has no reason to be seen by the network.
    let bind = std::env::args().nth(1).unwrap_or("127.0.0.1:8090".into());
    let (address, server) = start(&bind, Arc::new(Demo(Mutex::new(history))), stop)?;
    println!("http://{address}");
    // Nothing sets `stop`: the demonstration ends with Ctrl+C.
    let _ = server.join();
    Ok(())
}
