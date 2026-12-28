use super::*;
use crate::actions::tests::Fake;
use crate::config::SensorsConfig;
use crate::security::devices::DeviceStore;
use crate::sensors::Snapshot;
use serde_json::json;
use std::io::Cursor;
use std::sync::Arc;
use tokio::sync::watch;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn state_with(name: &str, config: Config) -> (Arc<AppState>, Dir) {
    let dir = std::env::temp_dir().join(format!(
        "sidedeck-test-backup-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let devices = DeviceStore::open(dir.join("devices.json")).unwrap();
    let (_tx, rx) = watch::channel(Some(Arc::new(Snapshot::default())));
    let (_ltx, lrx) = watch::channel(false);
    let state = AppState::new(
        dir.clone(),
        config,
        watch::channel(Default::default()).0,
        devices,
        rx,
        Arc::new(Fake::default()),
        lrx,
    );
    (state, Dir(dir))
}

fn png(shade: u8) -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, 20, 30, 255]));
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    images::process(&out.into_inner()).unwrap()
}

fn config_of(pages: Value) -> Config {
    serde_json::from_value(json!({ "pages": pages })).unwrap()
}

fn sample_pages(image: &str) -> Value {
    json!([{
        "id": "p1", "name": "One", "columns": 4, "rows": 3,
        "autoShow": { "programs": ["obs64.exe"] },
        "buttons": [
            { "id": "a", "label": "App", "image": image,
              "action": { "kind": "launch", "target": "C:\\Tools\\app.exe", "args": ["--x"], "cwd": "C:\\Tools" } },
            { "id": "k", "label": "Keys", "action": { "kind": "keys", "combo": ["ctrl", "c"] } },
            { "id": "f", "label": "Folder", "action": { "kind": "folder", "pages": [
                { "id": "p2", "name": "Inside", "buttons": [
                    { "id": "u", "label": "Web", "action": { "kind": "launch", "target": "https://example.com/" } },
                    { "id": "o", "label": "Back", "action": { "kind": "openPage", "pageId": "p1" } }
                ] }
            ] } }
        ],
        "indicators": []
    }])
}

fn file(pages: Value, images: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "format": "sidedeck-backup", "version": 1, "theme": "racing",
        "animation": "off", "autoPages": false, "pages": pages, "images": images,
    }))
    .unwrap()
}

fn one_button(button: Value) -> Value {
    json!([{ "id": "p", "name": "P", "buttons": [button] }])
}

fn refusal(bytes: &[u8]) -> Reason {
    parse(bytes).unwrap_err().reason
}

#[test]
fn an_export_holds_only_layout_appearance_and_images() {
    let (state, dir) = state_with("secrets", Config::default());
    let id = images::store(&dir.0, &png(1)).unwrap();
    let config = Config {
        port: 51111,
        lan_enabled: true,
        lan_port: 52222,
        discovery: false,
        check_updates: false,
        adb_auto_reverse: false,
        adb_auto_open: true,
        panel_brightness: Some(37),
        sensors: SensorsConfig {
            lhm_enabled: false,
            lhm_port: 53333,
            afterburner_enabled: false,
        },
        ..config_of(sample_pages(&id))
    };
    let (device_id, token) = lock(&state.devices).add("SecretTablet", 100).unwrap();
    state.tls_identity().unwrap();

    let bytes = export(&dir.0, &config).unwrap();
    let file: Value = serde_json::from_slice(&bytes).unwrap();
    let keys: Vec<&str> = file
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "animation",
            "autoPages",
            "format",
            "images",
            "pages",
            "theme",
            "version"
        ]
    );
    let text = String::from_utf8(bytes).unwrap();
    for secret in [
        "51111",
        "52222",
        "53333",
        "SecretTablet",
        &token,
        &device_id,
        "PRIVATE KEY",
        "CERTIFICATE",
        "lhm",
        "adb",
        "lanEnabled",
        "discovery",
        "checkUpdates",
        "panelBrightness",
    ] {
        assert!(!text.contains(secret), "{secret}");
    }
    assert_eq!(file["images"].as_object().unwrap().len(), 1);
}

#[test]
fn a_round_trip_restores_pages_appearance_and_images() {
    let (_, source) = state_with("round-source", Config::default());
    let id = images::store(&source.0, &png(2)).unwrap();
    let original = Config {
        theme: Theme::Aviation,
        animation: Animation::Smooth,
        auto_pages: false,
        ..config_of(sample_pages(&id))
    };
    let bytes = export(&source.0, &original).unwrap();

    let mine = Config {
        port: 50000,
        lan_enabled: true,
        adb_auto_open: true,
        panel_brightness: Some(70),
        ..Config::default()
    };
    let (state, dir) = state_with("round-target", mine.clone());
    let mut published = state.config_tx.subscribe();
    let session = Session::default();
    let shown = session.hold(parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        state.config().pages,
        mine.pages,
        "nothing before confirming"
    );
    let applied = apply(&state, &session, &shown.id).unwrap();

    assert_eq!(applied.pages, original.pages);
    assert_eq!(applied.theme, Theme::Aviation);
    assert_eq!(applied.animation, Animation::Smooth);
    assert!(!applied.auto_pages);
    assert_eq!((applied.port, applied.lan_enabled), (50000, true));
    assert!(applied.adb_auto_open);
    assert_eq!(applied.panel_brightness, Some(70), "this PC keeps its own");
    assert_eq!(*state.config(), applied);
    assert_eq!(published.borrow_and_update().pages, original.pages);
    assert_eq!(&*images::load(&dir.0, &id).unwrap(), png(2).as_slice());
    let on_disk = config::load_or_create(&dir.0).unwrap();
    assert_eq!(on_disk.pages, original.pages);
}

fn preview_of(pages: Value) -> Preview {
    let imported = parse(&file(pages, json!({}))).unwrap();
    Session::default().hold(imported).unwrap()
}

fn listed(preview: &Preview) -> Value {
    serde_json::to_value(&preview.actions).unwrap()
}

#[test]
fn the_preview_lists_every_action_in_file_order() {
    let image = png(3);
    let id = images::id_of(&image);
    let bytes = file(sample_pages(&id), json!({ &id: STANDARD.encode(&image) }));
    let session = Session::default();
    let shown = session.hold(parse(&bytes).unwrap()).unwrap();
    assert_eq!((shown.pages, shown.buttons, shown.images), (2, 5, 1));
    assert_eq!(
        listed(&shown),
        json!([
            { "label": "App", "action": { "kind": "launch", "target": "C:\\Tools\\app.exe",
                "args": ["--x"], "cwd": "C:\\Tools" } },
            { "label": "Keys", "action": { "kind": "keys", "combo": ["ctrl", "c"] } },
            { "label": "Web", "action": { "kind": "launch", "target": "https://example.com/",
                "args": [], "cwd": null } },
        ])
    );
}

/// Opens the Run box, types a command and presses Enter.
fn run_box_macro() -> Value {
    json!({ "kind": "macro", "steps": [
        { "kind": "keys", "combo": ["win", "r"] },
        { "kind": "delay", "ms": 500 },
        { "kind": "text", "text": "cmd /c del C:\\x" },
        { "kind": "keys", "combo": ["enter"] },
    ] })
}

#[test]
fn a_macro_that_types_a_command_is_shown_step_by_step() {
    let button = json!({ "id": "m", "label": "Volume", "action": run_box_macro() });
    let expected = json!([{ "label": "Volume", "action": run_box_macro() }]);
    assert_eq!(listed(&preview_of(one_button(button.clone()))), expected);

    let mut inner = button;
    for depth in 0..crate::actions::MAX_FOLDER_DEPTH {
        inner = json!({ "id": format!("f{depth}"), "label": "Folder", "action": {
            "kind": "folder",
            "pages": [{ "id": format!("in{depth}"), "name": "In", "buttons": [inner] }] } });
    }
    assert_eq!(listed(&preview_of(one_button(inner))), expected);
}

#[test]
fn text_system_media_and_microphone_buttons_are_listed() {
    let actions = [
        json!({ "kind": "text", "text": "shutdown /s\n" }),
        json!({ "kind": "system", "command": "shutdown" }),
        json!({ "kind": "media", "key": "playPause" }),
        json!({ "kind": "micMute", "mode": "toggle" }),
    ];
    let buttons: Vec<Value> = actions
        .iter()
        .enumerate()
        .map(|(n, action)| json!({ "id": format!("b{n}"), "label": "x", "action": action }))
        .collect();
    let shown = preview_of(json!([{ "id": "p", "name": "P", "buttons": buttons }]));
    let listed: Vec<Value> = shown
        .actions
        .iter()
        .map(|e| serde_json::to_value(&e.action).unwrap())
        .collect();
    let mut expected = actions.to_vec();
    expected[0] = json!({ "kind": "text", "text": "shutdown /s\u{23ce}\n" });
    assert_eq!(listed, expected);
}

#[test]
fn sound_buttons_are_listed_with_visible_names() {
    let action =
        |name: &str| json!({ "kind": "audioOutput", "devices": [{ "id": name, "name": name }] });
    let steps = |name: &str| json!({ "kind": "macro", "steps": [{ "kind": "volume", "level": 100 }, action(name)] });
    let buttons = [
        json!({ "id": "v", "label": "v", "action": { "kind": "volume", "level": 0 } }),
        json!({ "id": "o", "label": "o", "action": action("x\u{202e}") }),
        json!({ "id": "m", "label": "m", "action": steps("x\u{202e}") }),
    ];
    let shown = preview_of(json!([{ "id": "p", "name": "P", "buttons": buttons }]));
    let spelt = "x\\u{202e}";
    assert_eq!(
        listed(&shown),
        json!([
            { "label": "v", "action": { "kind": "volume", "level": 0 } },
            { "label": "o", "action": action(spelt) },
            { "label": "m", "action": steps(spelt) },
        ])
    );
}

#[test]
fn a_file_that_only_navigates_reports_nothing_to_run() {
    let shown = preview_of(json!([{ "id": "p", "name": "P", "buttons": [
        { "id": "n", "label": "Nothing" },
        { "id": "o", "label": "Go", "action": { "kind": "openPage", "pageId": "p" } },
        { "id": "f", "label": "Folder", "action": { "kind": "folder", "pages": [
            { "id": "q", "name": "Q", "buttons": [
                { "id": "b", "label": "Back", "action": { "kind": "openPage", "pageId": "p" } }
            ] }
        ] } }
    ] }]));
    assert_eq!(shown.buttons, 4);
    assert!(shown.actions.is_empty());
}

#[test]
fn hidden_characters_are_spelt_out() {
    for c in [
        '\0',
        '\r',
        '\u{a0}',
        '\u{ad}',
        '\u{61c}',
        '\u{180e}',
        '\u{200b}',
        '\u{2028}',
        '\u{2029}',
        '\u{202e}',
        '\u{2066}',
        '\u{206f}',
        '\u{3164}',
        '\u{feff}',
        '\u{e0000}',
        '\u{e0041}',
        '\u{e007f}',
        NEWLINE_MARK,
        TAB_MARK,
    ] {
        let spelt = format!("a{}b", c.escape_unicode());
        assert_eq!(visible(&format!("a{c}b")), spelt, "{c:?}");
    }
    let plain = "Ejecutar \u{f1} \u{2764}\u{fe0f}";
    assert_eq!(visible(plain), plain);
    assert_eq!(visible("a\nb\tc"), "a\\u{a}b\\u{9}c");
    assert_eq!(
        visible_typed("a\n\tb\u{202e}\n"),
        "a\u{23ce}\n\u{21e5}b\\u{202e}\u{23ce}\n"
    );
}

#[test]
fn every_text_of_an_action_goes_through_the_filter() {
    let hidden = "x\u{e0041}";
    let spelt = "x\\u{e0041}";
    let launch =
        |text: &str| json!({ "kind": "launch", "target": text, "args": [text], "cwd": text });
    let button = json!({ "id": "m", "label": hidden, "action": { "kind": "macro", "steps": [
        launch(hidden),
        { "kind": "text", "text": hidden },
    ] } });
    let single = json!({ "id": "l", "label": "l", "action": launch(hidden) });
    let shown = preview_of(json!([{ "id": "p", "name": "P", "buttons": [button, single] }]));
    assert_eq!(
        listed(&shown),
        json!([
            { "label": spelt, "action": { "kind": "macro", "steps": [
                launch(spelt),
                { "kind": "text", "text": spelt },
            ] } },
            { "label": "l", "action": launch(spelt) },
        ])
    );
}

#[test]
fn macros_and_confirmation_survive_a_round_trip() {
    let (_, source) = state_with("macro-round", Config::default());
    let original = config_of(one_button(
        json!({ "id": "m", "label": "M", "confirm": true,
        "action": run_box_macro() }),
    ));
    let imported = parse(&export(&source.0, &original).unwrap()).unwrap();
    assert_eq!(imported.config.pages, original.pages);
    assert!(imported.config.pages[0].buttons[0].confirm);
}

#[test]
fn malformed_oversized_and_newer_files_are_refused() {
    for bad in [
        &b""[..],
        b"not json",
        b"[1,2]",
        b"{}",
        br#"{"format":"other","version":1,"pages":[]}"#,
        br#"{"format":"sidedeck-backup","pages":[]}"#,
        br#"{"format":"sidedeck-backup","version":0,"pages":[]}"#,
        br#"{"format":"sidedeck-backup","version":"1","pages":[]}"#,
    ] {
        assert_eq!(refusal(bad), Reason::NotBackup, "{bad:?}");
    }
    let deep = "[".repeat(100_000);
    assert_eq!(refusal(deep.as_bytes()), Reason::NotBackup);
    assert_eq!(
        refusal(br#"{"format":"sidedeck-backup","version":2,"future":true}"#),
        Reason::Newer
    );
    assert_eq!(refusal(&vec![b' '; MAX_FILE_BYTES + 1]), Reason::TooLarge);
    for pages in [json!(null), json!({}), json!([1]), json!([{ "id": 5 }])] {
        assert_eq!(refusal(&file(pages, json!({}))), Reason::Invalid);
    }
    // The strict validation of a save applies.
    for button in [
        json!({ "id": "b", "label": "x", "action": { "kind": "launch", "target": "file:///x" } }),
        json!({ "id": "b", "label": "x", "action": { "kind": "format" } }),
        json!({ "id": "b", "label": "x", "action": { "kind": "openPage", "pageId": "gone" } }),
        json!({ "id": "b", "label": "x", "image": "../../config" }),
    ] {
        assert_eq!(
            refusal(&file(one_button(button), json!({}))),
            Reason::Invalid
        );
    }
}

#[test]
fn unknown_fields_are_ignored() {
    let pages = json!([{ "id": "p", "name": "P", "later": 1,
        "buttons": [{ "id": "b", "label": "x", "later": true }],
        "indicators": [{ "id": "i", "style": "number", "x": 1, "y": 0, "w": 1, "h": 1,
            "sensor": "fps", "later": "y" }] }]);
    let imported = parse(&file(pages, json!({}))).unwrap();
    assert_eq!(imported.config.pages[0].indicators.len(), 1);
    assert_eq!(imported.config.pages[0].buttons.len(), 1);
}

#[test]
fn ids_that_look_like_paths_are_refused() {
    for id in ["..", ".", "a/b", "..\\x", "C:x", "a\nb"] {
        for pages in [
            json!([{ "id": id, "name": "P" }]),
            one_button(json!({ "id": id, "label": "x" })),
            one_button(
                json!({ "id": "f", "label": "x", "action": { "kind": "folder",
                "pages": [{ "id": id, "name": "in" }] } }),
            ),
        ] {
            assert_eq!(refusal(&file(pages, json!({}))), Reason::Invalid, "{id:?}");
        }
    }
}

#[test]
fn bad_images_are_refused() {
    let good = STANDARD.encode(png(4));
    let id = images::id_of(&png(4));
    let svg = STANDARD.encode(br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#);
    let huge = "A".repeat(400_000);
    for images in [
        json!({ "../x": good }),
        json!({ &id: 5 }),
        json!({ &id: "!!!" }),
        json!({ &id: STANDARD.encode(b"\x89PNG\r\n\x1a\ntruncated") }),
        json!({ &id: svg }),
        json!({ &id: huge }),
        json!([good]),
    ] {
        assert_eq!(refusal(&file(json!([]), images)), Reason::BadImage);
    }
    let many: Map<String, Value> = (0..=MAX_IMAGES)
        .map(|n| (format!("{n:064}"), json!(good)))
        .collect();
    assert_eq!(
        refusal(&file(json!([]), Value::Object(many))),
        Reason::TooLarge
    );
}

#[test]
fn an_image_id_that_does_not_match_its_content_is_renamed() {
    let claimed = "a".repeat(64);
    let pages = one_button(json!({ "id": "b", "label": "x", "image": claimed }));
    let imported = parse(&file(pages, json!({ &claimed: STANDARD.encode(png(5)) }))).unwrap();
    assert_eq!(
        imported.config.pages[0].buttons[0].image,
        Some(images::id_of(&png(5)))
    );
    assert_eq!(imported.images, [png(5)]);
}

#[test]
fn a_confirmation_works_once_and_only_for_the_previewed_content() {
    let (state, _dir) = state_with("once", Config::default());
    let session = Session::default();
    let hold = |name: &str| {
        let pages = json!([{ "id": "p", "name": name }]);
        session
            .hold(parse(&file(pages, json!({}))).unwrap())
            .unwrap()
    };
    let first = hold("first");
    let second = hold("second");
    assert_ne!(first.id, second.id);
    assert!(apply(&state, &session, &first.id).is_err());
    assert!(apply(&state, &session, "nope").is_err());
    let applied = apply(&state, &session, &second.id).unwrap();
    assert_eq!(applied.pages[0].name, "second");
    assert!(apply(&state, &session, &second.id).is_err());

    let third = hold("third");
    session.cancel();
    assert!(apply(&state, &session, &third.id).is_err());
}

#[test]
fn a_failed_import_leaves_the_config_intact() {
    let (state, dir) = state_with("failure", Config::default());
    config::save(&dir.0, &state.config()).unwrap();
    let before = std::fs::read(dir.0.join("config.json")).unwrap();
    let session = Session::default();
    let image = png(6);
    let id = images::id_of(&image);
    let pages = one_button(json!({ "id": "b", "label": "x", "image": id }));
    let bytes = file(pages, json!({ &id: STANDARD.encode(&image) }));
    let unchanged = |session: &Session| {
        assert_eq!(*state.config(), Config::default());
        assert_eq!(std::fs::read(dir.0.join("config.json")).unwrap(), before);
        assert!(!can_undo(&state, session));
    };

    // The automatic backup cannot be written.
    std::fs::write(dir.0.join("backups"), b"in the way").unwrap();
    let shown = session.hold(parse(&bytes).unwrap()).unwrap();
    assert!(apply(&state, &session, &shown.id).is_err());
    unchanged(&session);
    std::fs::remove_file(dir.0.join("backups")).unwrap();

    // The images cannot be stored.
    std::fs::write(dir.0.join("images"), b"in the way").unwrap();
    let shown = session.hold(parse(&bytes).unwrap()).unwrap();
    assert!(apply(&state, &session, &shown.id).is_err());
    unchanged(&session);
    assert!(auto_backups(&dir.0).is_empty());
    std::fs::remove_file(dir.0.join("images")).unwrap();

    // The config cannot be written.
    std::fs::create_dir(dir.0.join("config.json.tmp")).unwrap();
    let shown = session.hold(parse(&bytes).unwrap()).unwrap();
    assert!(apply(&state, &session, &shown.id).is_err());
    unchanged(&session);
}

#[test]
fn undo_restores_the_previous_state_with_its_images_while_nothing_changed() {
    let (state, dir) = state_with("undo", Config::default());
    let id = images::store(&dir.0, &png(7)).unwrap();
    let mine = config_of(sample_pages(&id));
    state.config_tx.send_replace(Arc::new(mine.clone()));
    let session = Session::default();
    assert!(!can_undo(&state, &session));
    assert!(undo(&state, &session).is_err());

    let import = |session: &Session| {
        let pages = json!([{ "id": "new", "name": "New" }]);
        let shown = session
            .hold(parse(&file(pages, json!({}))).unwrap())
            .unwrap();
        apply(&state, session, &shown.id).unwrap()
    };
    import(&session);
    // The old picture may be collected meanwhile: the backup carries it.
    std::fs::remove_dir_all(dir.0.join("images")).unwrap();
    assert!(can_undo(&state, &session));
    let restored = undo(&state, &session).unwrap();
    assert_eq!(restored.pages, mine.pages);
    assert_eq!(restored.theme, mine.theme);
    assert!(images::load(&dir.0, &id).is_some());
    assert!(!can_undo(&state, &session));

    // Other settings do not matter, edited content does.
    import(&session);
    editor::set_lan(&state, true, false).unwrap();
    assert!(can_undo(&state, &session));
    let mut edited = (*state.config()).clone();
    edited.theme = Theme::Sport;
    editor::save_config(&state, edited).unwrap();
    assert!(!can_undo(&state, &session));
    assert!(undo(&state, &session).is_err());
    assert_eq!(state.config().theme, Theme::Sport);
}

#[test]
fn only_the_last_five_automatic_backups_are_kept() {
    let (state, dir) = state_with("rotation", Config::default());
    let session = Session::default();
    std::fs::create_dir_all(backups_dir(&dir.0)).unwrap();
    std::fs::write(backups_dir(&dir.0).join("mine.json"), b"keep").unwrap();
    for n in 0..8 {
        let pages = json!([{ "id": "p", "name": format!("v{n}") }]);
        let shown = session
            .hold(parse(&file(pages, json!({}))).unwrap())
            .unwrap();
        apply(&state, &session, &shown.id).unwrap();
    }
    let kept = auto_backups(&dir.0);
    assert_eq!(kept.len(), KEPT_BACKUPS);
    let names: Vec<String> = kept
        .iter()
        .map(|p| {
            let backup = parse(&read_capped(p).unwrap()).unwrap();
            backup.config.pages[0].name.clone()
        })
        .collect();
    assert_eq!(names, ["v2", "v3", "v4", "v5", "v6"]);
    assert!(backups_dir(&dir.0).join("mine.json").exists());
}

#[test]
fn a_picture_shared_by_two_buttons_survives_deleting_one() {
    let (state, dir) = state_with("shared-image", Config::default());
    let id = images::store(&dir.0, &png(8)).unwrap();
    let path = images::images_dir(&dir.0).join(format!("{id}.png"));
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - images::GC_MIN_AGE * 2)
        .unwrap();
    let button = |name: &str| json!({ "id": name, "label": "x", "image": id });
    let mut config = config_of(json!([{ "id": "p", "name": "P",
        "buttons": [button("a"), button("b")] }]));
    editor::save_config(&state, config.clone()).unwrap();
    config.pages[0].buttons.remove(0);
    editor::save_config(&state, config.clone()).unwrap();
    assert!(path.exists());
    config.pages[0].buttons.clear();
    editor::save_config(&state, config).unwrap();
    // Kept while the app runs, so that undo can bring the button back.
    assert!(path.exists());
    editor::collect_images(&state);
    assert!(!path.exists());
}
