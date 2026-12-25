//! Turns the TV off after a while without input, as long as Luma is what it shows.
use crate::i18n::Language;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant, SystemTime};

/// How long before the TV turns off Luma says so.
const WARNING: Duration = Duration::from_secs(60);

/// Minutes without input; 0 never turns the TV off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16")]
pub struct Limit(u16);

impl Default for Limit {
    fn default() -> Self {
        Self(15)
    }
}

impl TryFrom<u16> for Limit {
    type Error = &'static str;

    fn try_from(minutes: u16) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|limit| limit.0 == minutes)
            .ok_or("Unsupported idle time")
    }
}

impl Limit {
    pub const ALL: [Self; 7] = [
        Self(0),
        Self(5),
        Self(10),
        Self(15),
        Self(30),
        Self(60),
        Self(120),
    ];

    pub fn label(self, language: Language) -> String {
        let (key, value) = match self.0 {
            0 => return language.t("stateOff").into(),
            minutes @ 1..60 => ("rotationMinutes", minutes),
            minutes => ("rotationHours", minutes / 60),
        };
        language.t(key).replace("{n}", &value.to_string())
    }

    fn time(self) -> Option<Duration> {
        (self.0 > 0).then(|| Duration::from_secs(u64::from(self.0) * 60))
    }
}

// A damaged local preference must not discard the rest of the settings.
pub fn deserialize_limit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Limit, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).unwrap_or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Warn,
    /// Ask the TV what it shows, and turn it off if that is Luma.
    TurnOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Waiting,
    Warned,
    /// Decided for this idle time, whatever the TV showed. Only new input starts another.
    Done,
}

/// Time since the last input.
#[derive(Debug)]
pub struct Timer {
    since: Instant,
    stage: Stage,
    checked: (Instant, SystemTime),
}

impl Timer {
    pub fn new(now: Instant, clock: SystemTime) -> Self {
        Self {
            since: now,
            stage: Stage::Waiting,
            checked: (now, clock),
        }
    }

    /// Input arrived or Luma came to the front. True when that cancels a warning.
    pub fn touch(&mut self, now: Instant) -> bool {
        self.since = now;
        std::mem::replace(&mut self.stage, Stage::Waiting) == Stage::Warned
    }

    pub fn step(&mut self, limit: Limit, now: Instant, clock: SystemTime) -> Option<Step> {
        // A sleeping TV stops the first clock but not the second. Turning it on is input too.
        let (before, before_clock) = std::mem::replace(&mut self.checked, (now, clock));
        let slept = clock
            .duration_since(before_clock)
            .is_ok_and(|passed| passed > now - before + WARNING / 2);
        if slept {
            self.touch(now);
        }
        let time = limit.time()?;
        let idle = now - self.since;
        if self.stage != Stage::Done && idle >= time {
            self.stage = Stage::Done;
            Some(Step::TurnOff)
        } else if self.stage == Stage::Waiting && idle >= time - WARNING {
            self.stage = Stage::Warned;
            Some(Step::Warn)
        } else {
            None
        }
    }
}

/// Whether the TV is on and shows Luma, here under the app ID `luma`, or the screen saver over
/// it. Anything it does not answer clearly keeps it on.
pub fn may_turn_off(luma: &str, power: &Value, foreground: &Value) -> bool {
    matches!(power["state"].as_str(), Some("Active" | "Screen Saver"))
        && power.get("processing").is_none_or(Value::is_null)
        && foreground["appId"]
            .as_str()
            .is_some_and(|id| id == luma || id == "com.webos.app.screensaver")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MINUTE: Duration = Duration::from_secs(60);

    struct Clock(Instant, SystemTime);
    impl Clock {
        fn step(&self, timer: &mut Timer, limit: Limit, idle: Duration) -> Option<Step> {
            timer.step(limit, self.0 + idle, self.1 + idle)
        }
    }

    fn start() -> (Clock, Timer) {
        let clock = Clock(Instant::now(), SystemTime::now());
        let timer = Timer::new(clock.0, clock.1);
        (clock, timer)
    }

    #[test]
    fn warns_a_minute_early_and_decides_once() {
        let (clock, mut timer) = start();
        let limit = Limit::default();
        assert_eq!(limit, Limit(15));
        assert_eq!(clock.step(&mut timer, limit, MINUTE * 13), None);
        assert_eq!(clock.step(&mut timer, limit, MINUTE * 14), Some(Step::Warn));
        assert_eq!(clock.step(&mut timer, limit, MINUTE * 14), None);
        assert_eq!(
            clock.step(&mut timer, limit, MINUTE * 15),
            Some(Step::TurnOff)
        );
        // Another app was in front: leave the TV alone until Luma is used again.
        assert_eq!(clock.step(&mut timer, limit, MINUTE * 90), None);
        assert!(!timer.touch(clock.0 + MINUTE * 90));
        assert_eq!(clock.step(&mut timer, limit, MINUTE * 103), None);
        assert_eq!(
            clock.step(&mut timer, limit, MINUTE * 104),
            Some(Step::Warn)
        );
    }

    #[test]
    fn input_cancels_the_warning_and_starts_over() {
        let (clock, mut timer) = start();
        assert!(!timer.touch(clock.0));
        assert_eq!(
            clock.step(&mut timer, Limit(5), MINUTE * 4),
            Some(Step::Warn)
        );
        assert!(timer.touch(clock.0 + MINUTE * 4));
        assert_eq!(clock.step(&mut timer, Limit(5), MINUTE * 7), None);
        assert_eq!(
            clock.step(&mut timer, Limit(5), MINUTE * 8),
            Some(Step::Warn)
        );
        assert_eq!(
            clock.step(&mut timer, Limit(5), MINUTE * 9),
            Some(Step::TurnOff)
        );
    }

    #[test]
    fn off_never_turns_the_tv_off_and_sleep_starts_over() {
        let (clock, mut timer) = start();
        assert_eq!(clock.step(&mut timer, Limit(0), MINUTE * 600), None);

        let (clock, mut timer) = start();
        let limit = Limit(5);
        assert_eq!(clock.step(&mut timer, limit, MINUTE * 3), None);
        // Eight hours asleep: the steady clock stood still.
        let woken = clock.1 + MINUTE * 480;
        assert_eq!(timer.step(limit, clock.0 + MINUTE * 3, woken), None);
        assert_eq!(
            timer.step(limit, clock.0 + MINUTE * 4, woken + MINUTE),
            None
        );
        assert_eq!(
            timer.step(limit, clock.0 + MINUTE * 7, woken + MINUTE * 4),
            Some(Step::Warn)
        );
    }

    #[test]
    fn only_luma_or_its_screen_saver_on_a_running_tv_is_turned_off() {
        let on = json!({"returnValue": true, "state": "Active"});
        let front = |id: &str| json!({"returnValue": true, "appId": id});
        let luma = front("com.ecklf.luma");
        let may_turn_off =
            |power: &Value, front: &Value| may_turn_off("com.ecklf.luma", power, front);
        assert!(may_turn_off(&on, &luma));
        assert!(may_turn_off(
            &json!({"state": "Screen Saver"}),
            &front("com.webos.app.screensaver")
        ));
        for id in [
            "",
            "netflix",
            "com.webos.app.hdmi3",
            "com.webos.app.livetv",
            crate::platform::HOME_ID,
        ] {
            assert!(!may_turn_off(&on, &front(id)));
        }
        assert!(!may_turn_off(&on, &json!({"returnValue": true})));
        for state in [
            json!({"state": "Active Standby"}),
            json!({"state": "Suspend"}),
            json!({"state": "Screen Off"}),
            json!({"state": "Active", "processing": "Request Power Off"}),
            json!({}),
        ] {
            assert!(!may_turn_off(&state, &luma));
        }
        // In place of LG's Home, Luma is that app.
        let home = crate::platform::HOME_ID;
        assert!(super::may_turn_off(home, &on, &front(home)));
    }

    #[test]
    fn limits_are_a_closed_set_with_a_forgiving_preference() {
        for limit in Limit::ALL {
            let value = serde_json::to_value(limit).unwrap();
            assert_eq!(serde_json::from_value::<Limit>(value).unwrap(), limit);
            for language in Language::ALL {
                let label = limit.label(language);
                assert!(!label.is_empty() && !label.contains('{'));
            }
        }
        assert_eq!(Limit(15).label(Language::En), "15 min");
        assert_eq!(Limit(120).label(Language::En), "2 h");
        assert_eq!(Limit(0).label(Language::En), "Off");
        for invalid in [json!(7), json!("15"), Value::Null, json!(-5)] {
            assert!(serde_json::from_value::<Limit>(invalid.clone()).is_err());
            let preferences: crate::model::Preferences = serde_json::from_value(
                json!({"idle_off_minutes": invalid, "back_to_source": false}),
            )
            .unwrap();
            assert_eq!(preferences.idle_off_minutes, Limit::default());
            assert!(!preferences.back_to_source);
        }
        assert_eq!(
            crate::model::Preferences::default().idle_off_minutes,
            Limit(15)
        );
    }
}
