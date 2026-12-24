//! Trend of the last hours, kept in memory.
//!
//! It answers "is it rising?", and nothing more: the records of an installation belong to its
//! supervision or to the files of the product. A restart empties it.

use std::collections::VecDeque;

use serde::Serialize;

use crate::Panel;

/// One period of one channel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Point {
    /// Mean of the values received, `None` when there was none: the line is then broken.
    pub mean: Option<f64>,
    /// Highest value. A short leak must stay visible, and a mean alone would hide it.
    pub max: Option<f64>,
}

/// Values received during the current period.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    /// Sum and number: the mean is only computed once, at the end of the period.
    total: f64,
    count: u32,
    max: f64,
}

impl Sum {
    /// Adds a value. The first one is the maximum even when it is negative.
    fn add(&mut self, value: f64) {
        self.max = if self.count == 0 {
            value
        } else {
            self.max.max(value)
        };
        self.total += value;
        self.count += 1;
    }

    /// Result of the period, without any number when nothing was received.
    fn point(&self) -> Point {
        let known = self.count > 0;
        Point {
            mean: known.then(|| self.total / f64::from(self.count)),
            max: known.then_some(self.max),
        }
    }
}

/// Trend of one channel.
/// `points` never exceeds the capacity, so the memory of the instrument is bounded.
#[derive(Debug, Clone, Default)]
struct Track {
    id: u8,
    points: VecDeque<Point>,
    /// Period in progress: not in `points`, or the last point would change under the eyes.
    current: Sum,
}

/// Trend of all the channels, with a fixed size in memory.
#[derive(Debug, Clone)]
pub struct History {
    period_s: u64,
    /// Number of points of each channel.
    capacity: usize,
    /// Number of the current period since 1970, `None` before the first value.
    period: Option<u64>,
    /// One per channel seen so far, in the order of the panel.
    tracks: Vec<Track>,
}

/// JSON form, see [`History::to_json`].
/// Shared `period_s` and `end`: the points themselves need no date, which divides the size by two.
#[derive(Serialize)]
struct Export<'a> {
    period_s: u64,
    /// End of the last point, on the clock of the instrument.
    end: u64,
    channels: Vec<ExportTrack<'a>>,
}

/// Borrowed, as copying a day of points for each reader would be a waste.
#[derive(Serialize)]
struct ExportTrack<'a> {
    id: u8,
    points: &'a VecDeque<Point>,
}

impl Default for History {
    /// One point per minute for 24 hours: the shift of the day, with less than 50 KB per channel.
    fn default() -> Self {
        Self::new(60, 24 * 60)
    }
}

impl History {
    /// Creates an empty trend.
    ///
    /// # Arguments
    ///
    /// * `period_s` - duration of one point, at least one second
    /// * `capacity` - number of points kept, at least one
    pub fn new(period_s: u64, capacity: usize) -> Self {
        Self {
            period_s: period_s.max(1),
            capacity: capacity.max(1),
            period: None,
            tracks: Vec::new(),
        }
    }

    /// Adds the values of a panel. To be called regularly, several times per period.
    ///
    /// The clock of an instrument may jump: a jump forward leaves a hole, of at most the whole
    /// trend, and a jump backward continues the current period.
    pub fn record(&mut self, panel: &Panel) {
        // Periods start at round instants, so that two instruments can be compared.
        let now = panel.time / self.period_s;
        let elapsed = now.saturating_sub(self.period.unwrap_or(now));
        // Limited: after a jump of years, an endless loop would freeze the instrument.
        for _ in 0..elapsed.min(self.capacity as u64) {
            self.close_period();
        }
        self.period = Some(self.period.unwrap_or(now).max(now));

        for channel in &panel.channels {
            // A channel can appear later, when a product is configured without a restart.
            let index = match self.tracks.iter().position(|t| t.id == channel.id) {
                Some(index) => index,
                None => {
                    self.tracks.push(Track {
                        id: channel.id,
                        ..Track::default()
                    });
                    self.tracks.len() - 1
                }
            };
            // A missing value adds nothing: a period with some values is still a good period.
            if let Some(value) = channel.value {
                self.tracks[index].current.add(value);
            }
        }
    }

    /// Ends the current period of every channel, those without value included.
    /// All of them together: the points of two channels always have the same dates.
    fn close_period(&mut self) {
        for track in &mut self.tracks {
            // The oldest point leaves when a new one enters.
            if track.points.len() == self.capacity {
                track.points.pop_front();
            }
            track.points.push_back(track.current.point());
            track.current = Sum::default();
        }
    }

    /// Finished periods of a channel, the oldest first.
    pub fn points(&self, channel: u8) -> impl Iterator<Item = &Point> {
        self.tracks
            .iter()
            .filter(move |t| t.id == channel)
            .flat_map(|t| &t.points)
    }

    /// JSON sent to the web page. `end` is the instant that follows the last point.
    pub fn to_json(&self) -> String {
        let export = Export {
            period_s: self.period_s,
            end: self.period.unwrap_or(0) * self.period_s,
            channels: self
                .tracks
                .iter()
                .map(|t| ExportTrack {
                    id: t.id,
                    points: &t.points,
                })
                .collect(),
        };
        serde_json::to_string(&export).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Channel, Identity};

    /// Panel of one channel at a chosen instant.
    fn panel(time: u64, value: Option<f64>) -> Panel {
        let mut channel = Channel::new(1, "H2S", "ppm");
        channel.value = value;
        let mut panel = Panel::new(Identity::default(), vec![channel], vec![]);
        panel.time = time;
        panel
    }

    #[test]
    fn a_short_peak_stays_visible() {
        let mut history = History::new(60, 10);
        // Three readings in the first minute, one of them very high.
        for (time, value) in [(0, 1.0), (20, 100.0), (40, 1.0), (60, 5.0)] {
            history.record(&panel(time, Some(value)));
        }
        // The minute that has just begun is not shown yet.
        let points: Vec<_> = history.points(1).copied().collect();
        assert_eq!(
            points,
            [Point {
                mean: Some(34.0),
                max: Some(100.0)
            }]
        );
    }

    /// Two different holes: the analyzer had no value, or was not running.
    #[test]
    fn missing_values_break_the_line() {
        let mut history = History::new(60, 10);
        history.record(&panel(0, Some(-2.0)));
        // The analyzer runs, but has no value during the second minute.
        history.record(&panel(60, None));
        // Then nothing at all for two minutes, as when the program is frozen.
        history.record(&panel(240, Some(3.0)));
        let max: Vec<_> = history.points(1).map(|p| p.max).collect();
        // Slightly negative values are normal without gas, and must not become zero.
        assert_eq!(max, [Some(-2.0), None, None, None]);
    }

    #[test]
    fn the_size_is_limited_whatever_the_clock_does() {
        // Three points only, to reach the limit at once.
        let mut history = History::new(60, 3);
        history.record(&panel(0, Some(1.0)));
        // The battery of the clock was dead, then the network gave the time.
        history.record(&panel(1_800_000_000, Some(2.0)));
        assert_eq!(history.points(1).count(), 3);
        // Backward: nothing is lost nor added twice.
        // Three years back, as when someone corrects the date.
        history.record(&panel(1_700_000_000, Some(4.0)));
        assert_eq!(history.points(1).count(), 3);
        // The two last readings are in the same period: their mean proves that both were kept.
        history.record(&panel(1_800_000_060, None));
        assert_eq!(history.points(1).last().unwrap().mean, Some(3.0));
        assert!(
            history
                .to_json()
                .starts_with(r#"{"period_s":60,"end":1800000060,"#)
        );
    }
}
