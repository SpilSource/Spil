use spil_platform::PlatformError;

pub(crate) fn level(value: f32) -> Result<(), PlatformError> {
    if (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(PlatformError::InvalidArgument(
            "volume must be in 0.0..=1.0".into(),
        ))
    }
}

pub(crate) fn process_name(path: &str) -> &str {
    let name = path.rsplit_once(['\\', '/']).map_or(path, |(_, file)| file);
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => name,
    }
}

pub(crate) fn app_name(app: &str) -> Result<String, PlatformError> {
    if app.contains(['\\', '/', '\0']) || process_name(app).trim().is_empty() {
        return Err(PlatformError::InvalidArgument(
            "expected an executable name".into(),
        ));
    }
    Ok(process_name(app).to_lowercase())
}

pub(crate) fn update_sessions<T>(
    name: &str,
    sessions: impl Iterator<Item = (String, T)>,
    mut update: impl FnMut(T) -> Result<(), PlatformError>,
) -> Result<(), PlatformError> {
    let mut found = false;
    for (process, session) in sessions {
        if process.to_lowercase() == name {
            update(session)?;
            found = true;
        }
    }
    if found {
        Ok(())
    } else {
        Err(PlatformError::Unavailable(format!(
            "no audio session for `{name}`"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_must_be_finite_and_normalized() {
        for value in [0.0, 0.5, 1.0] {
            assert!(level(value).is_ok());
        }
        for value in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
            assert!(matches!(
                level(value),
                Err(PlatformError::InvalidArgument(_))
            ));
        }
    }

    #[test]
    fn focus_and_mixer_share_the_executable_stem() {
        assert_eq!(process_name(r"C:\Program Files\Foo.Bar.EXE"), "Foo.Bar");
        assert_eq!(process_name(r"C:\Folder.exe\Music.Player"), "Music.Player");
        assert_eq!(app_name("PLAYER.exe").unwrap(), app_name("player").unwrap());
        for invalid in ["", " ", ".exe", r"C:\player.exe", "foo/bar", "p\0layer"] {
            assert!(matches!(
                app_name(invalid),
                Err(PlatformError::InvalidArgument(_))
            ));
        }
    }

    #[test]
    fn changes_all_matching_sessions_but_not_similar_names() {
        let mut changed = Vec::new();
        let sessions = [
            ("Player".into(), 1),
            ("PlayerHelper".into(), 2),
            ("PLAYER".into(), 3),
        ];
        update_sessions("player", sessions.into_iter(), |id| {
            changed.push(id);
            Ok(())
        })
        .unwrap();
        assert_eq!(changed, [1, 3]);
    }

    #[test]
    fn missing_app_and_failed_write_are_reported() {
        let sessions = || [("other".to_string(), ())].into_iter();
        assert!(matches!(
            update_sessions("absent", sessions(), |_| Ok(())),
            Err(PlatformError::Unavailable(_))
        ));
        assert!(
            update_sessions("other", sessions(), |_| Err(PlatformError::Unavailable(
                "failed".into()
            )))
            .is_err()
        );
    }
}
