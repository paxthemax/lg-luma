use super::*;
use crate::recents::{self, Command};

#[test]
fn legacy_back_preference_is_ignored_without_losing_other_settings() {
    let prefs: crate::model::Preferences = serde_json::from_value(json!({
        "recent_apps_behavior":"short_press", "reduced_motion":true
    }))
    .unwrap();
    assert!(prefs.reduced_motion);
    for data in [
        serde_json::to_value(&prefs).unwrap(),
        serde_json::to_value(crate::web_settings::Settings::of(&prefs)).unwrap(),
    ] {
        assert!(data.get("recent_apps_behavior").is_none());
    }
}

#[test]
fn system_history_preserves_order_and_inputs_and_rejects_invalid_entries() {
    let entries = recents::normalize(&json!({"ready": true, "recentsAppList": [
        {"appId":"youtube.leanback.v4", "title":" YouTube\n "},
        {"appId":"com.ecklf.luma"}, {"appId":"com.webos.app.home"},
        {"appId":"com.luma.launcher"}, {"appId":"invalid; command"},
        {"appId":"com.webos.app.hdmi1", "title":"Console"},
        {"appId":"netflix", "title":"Netflix"},
        {"appId":"youtube.leanback.v4", "title":"Duplicate"}
    ]}))
    .unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|e| e.app.id.as_str())
            .collect::<Vec<_>>(),
        ["youtube.leanback.v4", "com.webos.app.hdmi1", "netflix"]
    );
    assert_eq!(entries[0].app.title, "YouTube");
    assert!(recents::normalize(&json!({"ready":false,"recentsAppList":[]})).is_err());
    assert!(recents::normalize(&json!({})).is_err());
    assert!(recents::normalize(&json!({"recentsAppList":{}})).is_err());
}

#[test]
fn actions_match_stock_home_without_synthetic_process_kills() {
    assert_eq!(
        Command::Close("netflix".into()).request().unwrap(),
        (
            "luna://com.webos.service.recent/removeRecent",
            json!({"appId":"netflix"})
        )
    );
    assert_eq!(
        Command::Launch("netflix".into()).request().unwrap(),
        (
            "luna://com.webos.service.applicationmanager/launch",
            json!({
                "id":"netflix", "params":{}, "reason":"recent",
                "checkUpdateOnLaunch":true, "autoInstallation":true
            })
        )
    );
    for id in [
        "com.ecklf.luma",
        "com.webos.app.home",
        "invalid'; command",
        "",
    ] {
        assert!(Command::Close(id.into()).request().is_err());
        assert!(Command::Launch(id.into()).request().is_err());
    }
}

fn native_key(scancode: u32, keycode: i32, down: bool) -> sdl2::event::Event {
    use sdl2::sys;
    // SAFETY: a zeroed SDL event has initialized scalar keyboard fields. Write
    // the native extension scancode through its integer ABI representation,
    // without constructing an invalid host SDL_Scancode enum discriminant.
    let mut raw: sys::SDL_Event = unsafe { std::mem::zeroed() };
    raw.key.type_ = if down {
        sys::SDL_EventType::SDL_KEYDOWN
    } else {
        sys::SDL_EventType::SDL_KEYUP
    } as u32;
    raw.key.keysym.sym = keycode;
    unsafe {
        std::ptr::addr_of_mut!(raw.key.keysym.scancode)
            .cast::<u32>()
            .write(scancode);
    }
    crate::sdl_events::decode(raw, true)
}

#[test]
fn native_home_survives_an_unmapped_or_layout_dependent_keycode() {
    use sdl2::{event::Event, keyboard::Keycode};
    for down in [true, false] {
        for keycode in [
            0,
            crate::sdl_events::WEBOS_HOME_KEYCODE,
            i32::from(Keycode::LGui),
        ] {
            let key = match native_key(384, keycode, down) {
                Event::KeyDown { keycode, .. } | Event::KeyUp { keycode, .. } => keycode.unwrap(),
                _ => panic!("Not a keyboard event"),
            };
            assert_eq!(i32::from(key), crate::sdl_events::WEBOS_HOME_KEYCODE);
        }
    }
}

#[test]
fn native_back_and_exit_survive_an_unmapped_or_layout_dependent_keycode() {
    use sdl2::{event::Event, keyboard::Keycode};
    for down in [true, false] {
        for keycode in [0, crate::WEBOS_BACK_KEYCODE, i32::from(Keycode::A)] {
            let event = native_key(482, keycode, down);
            assert!(matches!(
                event,
                Event::KeyDown {
                    keycode: Some(Keycode::AcBack),
                    ..
                } | Event::KeyUp {
                    keycode: Some(Keycode::AcBack),
                    ..
                }
            ));
        }
        let event = native_key(505, 0, down);
        let key = match event {
            Event::KeyDown { keycode, .. } | Event::KeyUp { keycode, .. } => keycode.unwrap(),
            _ => panic!("Not a keyboard event"),
        };
        assert_eq!(i32::from(key), crate::sdl_events::WEBOS_EXIT_KEYCODE);
    }
    for scancode in [484, 485] {
        assert!(matches!(
            native_key(scancode, (1 << 30) | scancode as i32, true),
            Event::KeyDown { keycode: None, .. }
        ));
    }
    assert!(matches!(
        native_key(41, i32::from(Keycode::Escape), true),
        Event::KeyDown {
            keycode: Some(Keycode::Escape),
            ..
        }
    ));
}

#[test]
fn short_back_from_other_pages_returns_home_and_then_leaves_for_the_last_source() {
    for page in [1, 2] {
        let mut state = ready();
        state.open(page);
        assert!(!state.back_leaves());
        assert!(state.back().is_empty());
        assert_eq!(state.page, Page::Home);
        assert!(state.back_leaves());
        // Back itself only ever closes things: many places call it for that.
        let focus = state.focus.clone();
        for _ in 0..2 {
            assert!(state.back().is_empty());
            assert_eq!(state.focus, focus);
        }
    }
}

#[test]
fn back_closes_or_cancels_first_and_leaves_only_a_bare_home() {
    let mut state = ready();
    assert!(state.back_leaves());
    state.overlay = Some(crate::state::Overlay::Settings);
    assert!(!state.back_leaves());
    state.back();
    assert!(state.back_leaves());
    state.moving = Some(state.inventory.apps[0].id.clone());
    assert!(!state.back_leaves());
    state.back();
    assert!(state.back_leaves());
    // One launch at a time.
    state.launching = true;
    assert!(!state.back_leaves());
    state.launching = false;
    state.preferences.back_to_source = false;
    assert!(!state.back_leaves());
}

#[test]
fn back_leaves_home_on_release_and_a_long_press_does_not() {
    use crate::BackPress;
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut state = ready();
    let press = BackPress::down(&state, start).unwrap();
    assert!(press.leaves(&state, start + Duration::from_millis(80)));
    assert!(press.leaves(&state, start + Duration::from_millis(999)));
    assert!(!press.leaves(&state, start + Duration::from_secs(1)));
    // Something opened while the button was down.
    state.overlay = Some(crate::state::Overlay::Settings);
    assert!(!press.leaves(&state, start + Duration::from_millis(80)));
    // The press that closes a menu or a page never leaves as well.
    assert!(BackPress::down(&state, start).is_none());
    state.back();
    state.open(2);
    assert!(BackPress::down(&state, start).is_none());
}

#[test]
fn the_last_source_is_the_newest_app_or_input_and_never_luma() {
    let history = |ids: &[&str]| {
        let entries: Vec<_> = ids.iter().map(|id| json!({"appId": id})).collect();
        Ok(json!({"returnValue": true, "recentsAppList": entries}))
    };
    let reopened = |known: Option<&str>, history| {
        let mut opened = None;
        let known = known.map(str::to_owned);
        let result = recents::reopen(&recents::Front::Luma, known, history, |id| {
            opened = Some(id.to_owned());
            Ok(())
        });
        assert_eq!(result.as_ref().ok().cloned().flatten(), opened);
        result
    };
    let some = |id: &str| Ok(Some(id.to_owned()));
    let luma = crate::platform::APP_ID;
    assert_eq!(
        reopened(None, history(&[luma, "com.webos.app.hdmi2", "netflix"])),
        some("com.webos.app.hdmi2")
    );
    assert_eq!(
        reopened(
            Some("youtube.leanback.v4"),
            history(&[crate::platform::HOME_ID, "netflix"])
        ),
        some("netflix")
    );
    // Without a usable history, what Luma opened last.
    assert_eq!(reopened(Some("netflix"), history(&[luma])), some("netflix"));
    assert_eq!(
        reopened(Some("luma.usb.sda1"), Err("denied".into())),
        some("luma.usb.sda1")
    );
    assert_eq!(reopened(None, history(&[])), Ok(None));
    assert_eq!(reopened(None, Err("denied".into())), Err("denied".into()));
    let busy = |_: &str| Err("busy".into());
    assert!(recents::reopen(&recents::Front::Luma, None, history(&["netflix"]), busy).is_err());
}

#[test]
fn the_last_source_button_swaps_the_last_two_sources() {
    use recents::Front;
    let hdmi = "com.webos.app.hdmi3";
    let swap = |front: Front, known: Option<&str>, ids: &[&str]| {
        let entries: Vec<_> = ids.iter().map(|id| json!({"appId": id})).collect();
        let history = Ok(json!({"returnValue": true, "recentsAppList": entries}));
        recents::reopen(&front, known.map(str::to_owned), history, |_| Ok(())).unwrap()
    };
    let showing = |id: &str| Front::behind(Ok(json!({"returnValue": true, "appId": id})));
    assert_eq!(
        swap(showing(hdmi), None, &[hdmi, "netflix", "browser"]).as_deref(),
        Some("netflix")
    );
    assert_eq!(
        swap(showing("netflix"), None, &["netflix", hdmi]).as_deref(),
        Some(hdmi)
    );
    // LG's settings are not in the history: the newest entry is what they cover.
    assert_eq!(
        swap(showing("com.palm.app.settings"), None, &[hdmi, "netflix"]).as_deref(),
        Some(hdmi)
    );
    // Without a usable name, the newest entry is the one in front.
    for unnamed in [showing(""), showing(crate::platform::APP_ID)] {
        assert_eq!(unnamed, Front::Unknown);
        assert_eq!(
            swap(unnamed, None, &[hdmi, "netflix"]).as_deref(),
            Some("netflix")
        );
    }
    assert_eq!(Front::behind(Err("denied".into())), Front::Unknown);
    // Nothing to swap with, and never a second launch of what is already there.
    assert_eq!(swap(showing(hdmi), None, &[hdmi]), None);
    assert_eq!(swap(showing(hdmi), Some(hdmi), &[hdmi]), None);
    assert_eq!(
        swap(showing(hdmi), Some("netflix"), &[hdmi]).as_deref(),
        Some("netflix")
    );
}

#[test]
fn the_last_source_button_works_over_other_apps_and_opens_one_at_a_time() {
    use crate::state::Effect;
    let mut state = ready();
    assert_eq!(state.last_source_button(true), [Effect::LastSource]);
    assert_eq!(state.last_source_button(false), [Effect::SwapSource]);
    // The switch for Back on Home is about Back alone.
    state.preferences.back_to_source = false;
    assert_eq!(state.last_source_button(true), [Effect::LastSource]);
    state.launching = true;
    assert!(state.last_source_button(true).is_empty());
    assert!(state.last_source_button(false).is_empty());
}

#[test]
fn turning_off_when_idle_is_chosen_in_settings_and_warns_until_input() {
    use crate::idle::Limit;
    use crate::model::Preferences;
    use crate::state::{Effect, IDLE_OFF_SETTING, Subpage, Target};
    let limit = |minutes: u16| Limit::try_from(minutes).unwrap();
    let mut state = ready();
    assert_eq!(state.preferences.idle_off_minutes, limit(15));
    state.open(2);
    state.focus = Target::Setting(IDLE_OFF_SETTING);
    assert!(controls(&state).iter().any(|c| c.target == state.focus));
    assert!(state.activate().is_empty());
    assert_eq!(state.subpage, Some(Subpage::IdleOff));
    assert_eq!(state.focus, Target::Choice(3));
    for _ in 0..3 {
        state.navigate(Direction::Up);
    }
    assert_eq!(state.focus, Target::Choice(0));
    assert_eq!(state.activate(), [Effect::Save]);
    assert_eq!(state.preferences.idle_off_minutes, limit(0));
    assert_eq!(state.focus, Target::Setting(IDLE_OFF_SETTING));
    let saved = serde_json::to_value(&state.preferences).unwrap();
    assert_eq!(saved["idle_off_minutes"], 0);
    let loaded: Preferences = serde_json::from_value(saved).unwrap();
    assert_eq!(loaded.idle_off_minutes, limit(0));

    // Paired pages change it only when they say so.
    let mut settings = crate::web_settings::Settings::of(&loaded);
    settings.idle_off_minutes = None;
    state.apply_web_settings(settings.clone());
    assert_eq!(state.preferences.idle_off_minutes, limit(0));
    settings.idle_off_minutes = Some(limit(30));
    assert_eq!(state.apply_web_settings(settings), [Effect::Save]);
    assert_eq!(state.preferences.idle_off_minutes, limit(30));

    // The warning outlives an ordinary notice, and ending it removes only itself.
    state.notify("Other");
    state.end_idle_warning();
    assert!(state.notice.is_some());
    state.warn_idle();
    state.notice.as_mut().unwrap().1 -= std::time::Duration::from_secs(50);
    state.tick();
    assert!(state.notice.is_some());
    state.end_idle_warning();
    assert!(state.notice.is_none() && !state.idle_warning);
}

#[test]
fn returning_to_the_last_source_reports_back_and_counts_no_launch() {
    let mut state = ready();
    let id = state.inventory.apps[0].id.clone();
    let title = state.inventory.apps[0].title.clone();
    crate::last_source_opened(&mut state, true, Ok(Some(id.clone())));
    assert!(state.notice.is_none());
    assert!(state.preferences.app_launch_counts.is_empty());
    crate::last_source_opened(&mut state, false, Ok(Some(id)));
    assert!(state.notice.as_ref().unwrap().0.contains(&title));
    crate::last_source_opened(&mut state, true, Ok(None));
    assert_eq!(
        state.notice.as_ref().unwrap().0,
        "There’s no recent app or input to return to."
    );
    crate::last_source_opened(&mut state, true, Err("busy".into()));
    assert_eq!(
        state.notice.as_ref().unwrap().0,
        "This app couldn’t be opened."
    );
}

#[test]
fn returning_to_the_last_source_is_on_unless_turned_off_in_settings() {
    use crate::model::Preferences;
    use crate::state::{BACK_TO_SOURCE_SETTING, Effect, Target};
    assert!(Preferences::default().back_to_source);
    let mut older: Preferences = serde_json::from_value(json!({"hour_24": true})).unwrap();
    older.sanitize();
    assert!(older.back_to_source);
    let mut state = ready();
    state.open(2);
    state.focus = Target::Setting(BACK_TO_SOURCE_SETTING);
    assert!(controls(&state).iter().any(|c| c.target == state.focus));
    assert_eq!(state.activate(), [Effect::Save]);
    assert!(!state.preferences.back_to_source);
    let saved = serde_json::to_vec(&state.preferences).unwrap();
    let loaded: Preferences = serde_json::from_slice(&saved).unwrap();
    assert!(!loaded.back_to_source);
    // Paired pages change it only when they say so.
    let mut settings = crate::web_settings::Settings::of(&loaded);
    settings.back_to_source = None;
    state.apply_web_settings(settings.clone());
    assert!(!state.preferences.back_to_source);
    settings.back_to_source = Some(true);
    assert_eq!(state.apply_web_settings(settings), [Effect::Save]);
    assert!(state.preferences.back_to_source);
}

#[test]
fn home_header_has_only_inputs_and_clock_settings() {
    let state = ready();
    let header: Vec<_> = controls(&state)
        .into_iter()
        .filter(|control| control.rect.y < 120.)
        .collect();
    assert_eq!(
        header.len(),
        state
            .inventory
            .inputs
            .iter()
            .filter(|input| state.preferences.input_visible(input))
            .count()
            + 1
    );
    assert!(
        header
            .iter()
            .all(|control| matches!(control.target, Target::Input(_) | Target::SettingsMenu))
    );
}
