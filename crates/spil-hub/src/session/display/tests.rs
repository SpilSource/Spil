use image::{ImageFormat, RgbImage};
use spil_assets::Store;
use spil_protocol::jsonrpc::code;
use spil_protocol::render::{Activity, Tone};
use spil_protocol::{AssetHash, ControlContent, DisplayTier, RichButton};

use super::adapt;

fn button() -> RichButton {
    RichButton {
        label: "Mute".into(),
        icon: None,
        tone: Tone::Neutral,
        active: false,
        available: true,
        activity: Activity::Idle,
    }
}

#[test]
fn rich_is_lossless_and_clear_or_no_display_needs_no_store() {
    let rich = ControlContent::Rich(RichButton {
        label: "🌙 · 21°C".into(),
        icon: Some("moon".into()),
        activity: Activity::Pending,
        ..button()
    });
    assert_eq!(
        adapt(rich.clone(), DisplayTier::Rich, None),
        Ok(rich.clone())
    );
    assert_eq!(
        adapt(rich, DisplayTier::None, None),
        Ok(ControlContent::Clear)
    );
    for tier in [
        DisplayTier::Rich,
        DisplayTier::Led,
        DisplayTier::RgbLed,
        DisplayTier::Bitmap { w: 72, h: 72 },
        DisplayTier::None,
    ] {
        assert_eq!(
            adapt(ControlContent::Clear, tier, None),
            Ok(ControlContent::Clear)
        );
    }
}

fn led(b: &RichButton) -> bool {
    let content = adapt(ControlContent::Rich(b.clone()), DisplayTier::Led, None).unwrap();
    let ControlContent::Led { on } = content else {
        panic!("expected monochrome output, got {content:?}");
    };
    on
}

fn rgb(b: &RichButton) -> [u8; 3] {
    let content = adapt(ControlContent::Rich(b.clone()), DisplayTier::RgbLed, None).unwrap();
    let ControlContent::RgbLed { rgb } = content else {
        panic!("expected RGB output, got {content:?}");
    };
    rgb
}

#[test]
fn unavailable_overrides_activity_and_activity_overrides_toggle_state() {
    let mut b = button();
    assert!(!led(&b));
    b.activity = Activity::Pending;
    assert!(led(&b));
    let [r, g, blue] = rgb(&b);
    assert!(r > g && g > blue);
    b.activity = Activity::Done;
    assert!(led(&b));
    let [r, g, blue] = rgb(&b);
    assert!(g > r && g > blue);
    b.active = true;
    b.activity = Activity::Failed;
    assert!(!led(&b));
    let [r, g, blue] = rgb(&b);
    assert!(r > g && r > blue);
    b.activity = Activity::Idle;
    assert!(led(&b));
    b.available = false;
    for activity in [
        Activity::Idle,
        Activity::Pending,
        Activity::Done,
        Activity::Failed,
    ] {
        b.activity = activity;
        assert!(!led(&b));
        assert_eq!(rgb(&b), [0; 3]);
    }
}

#[test]
fn idle_rgb_preserves_tone_and_brightens_active_buttons() {
    let mut palette = std::collections::HashSet::new();
    for tone in [
        Tone::Neutral,
        Tone::Accent,
        Tone::Positive,
        Tone::Warning,
        Tone::Danger,
    ] {
        let mut b = RichButton { tone, ..button() };
        let dim = rgb(&b);
        assert_ne!(dim, [0; 3]);
        b.active = true;
        let bright = rgb(&b);
        assert!(bright.into_iter().zip(dim).all(|(a, i)| a > i));
        assert!(palette.insert(bright));
    }
}

fn bitmap(store: &Store, b: &RichButton, w: u16, h: u16) -> AssetHash {
    let content = adapt(
        ControlContent::Rich(b.clone()),
        DisplayTier::Bitmap { w, h },
        Some(store),
    )
    .unwrap();
    let ControlContent::Bitmap { asset } = content else {
        panic!("expected bitmap");
    };
    asset
}

fn png(store: &Store, asset: AssetHash) -> RgbImage {
    let bytes = store.read(asset).unwrap();
    assert_eq!(spil_assets::hash(&bytes), asset);
    image::load_from_memory_with_format(&bytes, ImageFormat::Png)
        .unwrap()
        .to_rgb8()
}

#[test]
fn bitmap_checks_dimensions_before_requiring_storage() {
    for (w, h) in [(0, 72), (72, 0), (257, 1), (1, 257), (u16::MAX, u16::MAX)] {
        let error = adapt(
            ControlContent::Rich(button()),
            DisplayTier::Bitmap { w, h },
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, code::INVALID_PARAMS);
    }
    let error = adapt(
        ControlContent::Rich(button()),
        DisplayTier::Bitmap { w: 72, h: 72 },
        None,
    )
    .unwrap_err();
    assert_eq!(error.code, code::INTERNAL_ERROR);
}

#[test]
fn stored_png_is_repeatable_and_keeps_requested_dimensions_even_at_extremes() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let b = RichButton {
        label: "Status 🌡️ 23°C ".repeat(1000),
        icon: Some("sun".into()),
        ..button()
    };
    for (w, h) in [
        (1, 1),
        (1, 256),
        (256, 1),
        (5, 8),
        (9, 17),
        (72, 44),
        (256, 256),
    ] {
        let hash = bitmap(&store, &b, w, h);
        assert_eq!(bitmap(&store, &b, w, h), hash);
        assert_eq!(png(&store, hash).dimensions(), (w.into(), h.into()));
    }
}

#[test]
fn smallest_two_letter_label_reads_hi_instead_of_a_placeholder() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let b = RichButton {
        label: "Hi".into(),
        ..button()
    };
    let pixels = png(&store, bitmap(&store, &b, 11, 7));
    let lines: Vec<String> = pixels
        .rows()
        .map(|row| {
            row.map(|pixel| if pixel[0] > 170 { '#' } else { '.' })
                .collect()
        })
        .collect();
    assert_eq!(
        lines,
        [
            "#...#.#####",
            "#...#...#..",
            "#...#...#..",
            "#####...#..",
            "#...#...#..",
            "#...#...#..",
            "#...#.#####",
        ]
    );
}

#[test]
fn two_line_label_has_clearance_from_status_strip() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let b = RichButton {
        label: "Share screen".into(),
        icon: Some("monitor".into()),
        activity: Activity::Pending,
        ..button()
    };
    let tile = png(&store, bitmap(&store, &b, 72, 72));
    let amber = rgb(&b);
    let bar = (0..72).find(|y| tile.get_pixel(0, *y).0 == amber).unwrap();
    let last_text = tile
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0.iter().all(|c| *c > 220))
        .map(|(_, y, _)| y)
        .max()
        .unwrap();
    assert!(
        last_text + 1 < bar,
        "text ends at {last_text}, strip starts at {bar}"
    );
}

#[test]
fn labels_icons_and_status_are_independent_visual_signals() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let mut b = RichButton {
        icon: Some("mic".into()),
        ..button()
    };
    let idle = bitmap(&store, &b, 72, 72);
    b.label = "Live".into();
    assert_ne!(bitmap(&store, &b, 72, 72), idle);
    b.label = "Mute".into();
    b.icon = Some("mic-off".into());
    assert_ne!(bitmap(&store, &b, 72, 72), idle);
    b.icon = Some("mic".into());
    let mut states = std::collections::HashSet::from([idle]);
    b.active = true;
    for activity in [
        Activity::Idle,
        Activity::Pending,
        Activity::Done,
        Activity::Failed,
    ] {
        b.activity = activity;
        assert!(states.insert(bitmap(&store, &b, 72, 72)));
    }
    b.available = false;
    assert!(states.insert(bitmap(&store, &b, 72, 72)));
}

#[test]
fn stored_icon_is_composited_and_invalid_or_missing_media_keeps_the_label() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="red"/></svg>"#;
    let source = store.put(svg).unwrap();
    let mut b = RichButton {
        icon: Some(source.to_string()),
        ..button()
    };
    let hash = bitmap(&store, &b, 96, 64);
    assert_ne!(source, hash);
    let image = png(&store, hash);
    assert!(image.pixels().any(|p| p.0 == [255, 0, 0]));
    assert!(image.pixels().any(|p| p.0.iter().all(|c| *c > 220)));
    for invalid in [
        store.put(b"not an image").unwrap(),
        AssetHash::from_digest([0; 32]),
    ] {
        b.icon = Some(invalid.to_string());
        let fallback = png(&store, bitmap(&store, &b, 96, 64));
        assert!(fallback.pixels().any(|p| p.0.iter().all(|c| *c > 220)));
    }
}
