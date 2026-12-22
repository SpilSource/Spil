use super::*;
use spil_assets::hash;
use spil_model::asset::MediaType;
use std::cell::RefCell;

async fn run(
    store: &Store,
    requests: &[Request],
    mode: Mode,
    remote: Option<&impl Remote>,
    audit: &mut Vec<Report>,
) -> Result<Vec<Report>, Error> {
    batch(store, requests, mode, remote, audit, None).await
}

const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>"#;

fn url(pin: Option<AssetHash>) -> Request {
    Request {
        source: AssetRef::Url {
            url: "https://CDN.example/key".parse().unwrap(),
            sha256: pin,
        },
        kind: AssetKind::Icon,
    }
}

#[tokio::test]
async fn reviewed_path_refresh_checks_candidate_not_previous_hash() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let path = dir.path().join("assets/key.svg");
    std::fs::write(&path, SVG).unwrap();
    let request = |pin| Request {
        source: AssetRef::Path {
            path: "assets/key.svg".parse().unwrap(),
            sha256: pin,
        },
        kind: AssetKind::Icon,
    };
    let mut audit = Vec::new();
    let remote = None::<&Fetcher>;
    run(&store, &[request(None)], Mode::Apply, remote, &mut audit)
        .await
        .unwrap();
    let next = [SVG, b"\n"].concat();
    std::fs::write(&path, &next).unwrap();
    let check = run(
        &store,
        &[request(None)],
        Mode::CheckRefresh,
        remote,
        &mut audit,
    )
    .await;
    assert!(check.is_ok(), "{check:?}");
    let pin = request(Some(hash(&next)));
    assert!(plan(&store, std::slice::from_ref(&pin)).await.is_err());
    let mut db = Audit::open(&dir.path().join("audit.db")).await.unwrap();
    let refs = [request(None)];
    let stale = resolve_reviewed(
        &store,
        &refs,
        Mode::Refresh,
        remote,
        &mut db,
        "admin",
        Some(hash(SVG)),
    )
    .await;
    assert!(matches!(stale, Err(Error::Conflict)));
    for pinned in [request(Some(hash(SVG))), pin] {
        assert!(
            resolve_reviewed(
                &store,
                &[pinned],
                Mode::Refresh,
                remote,
                &mut db,
                "admin",
                Some(hash(&next))
            )
            .await
            .is_err()
        );
    }
    assert!(store.read(hash(&next)).is_err());
    resolve_reviewed(
        &store,
        &refs,
        Mode::Refresh,
        remote,
        &mut db,
        "admin",
        Some(hash(&next)),
    )
    .await
    .unwrap();
    assert_eq!(store.read(hash(&next)).unwrap(), next);
}

struct Fake {
    body: Result<Option<Vec<u8>>, String>,
    calls: RefCell<Vec<(usize, Option<String>)>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            body: Ok(Some(SVG.to_vec())),
            calls: RefCell::default(),
        }
    }
}

impl Remote for Fake {
    async fn get(&self, _url: &AssetUrl, limit: usize, etag: Option<&str>) -> Reply {
        self.calls
            .borrow_mut()
            .push((limit, etag.map(str::to_string)));
        Reply {
            body: self.body.clone(),
            etag: Some("\"v1\"".into()),
            trace: vec!["cdn.example -> 192.0.2.1".into()],
        }
    }
}

#[tokio::test]
async fn offline_plan_and_apply_never_recontact_a_vendored_source() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let fake = Fake::new();
    let mut audit = Vec::new();
    let refs = [url(None)];
    let plan = run(&store, &refs, Mode::Plan, Some(&fake), &mut audit)
        .await
        .unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].outcome, Outcome::NeedsResolve);
    assert_eq!(plan[0].host.as_deref(), Some("cdn.example"));
    assert!(audit.is_empty() && fake.calls.borrow().is_empty());
    let report = run(&store, &refs, Mode::Apply, Some(&fake), &mut audit)
        .await
        .unwrap();
    assert_eq!(report[0].after.unwrap().hash, hash(SVG));
    assert_eq!(audit.last().unwrap().trace, ["cdn.example -> 192.0.2.1"]);
    for mode in [Mode::Plan, Mode::Apply] {
        let report = run(&store, &refs, mode, Some(&fake), &mut audit)
            .await
            .unwrap();
        assert_eq!(report[0].outcome, Outcome::Unchanged);
    }
    assert_eq!(*fake.calls.borrow(), [(1024 * 1024, None)]);
    let mut lock = store.load_lock().unwrap();
    lock.entries.values_mut().next().unwrap().media_type = MediaType::Png;
    store.save_lock(&lock).unwrap();
    assert!(
        run(&store, &refs, Mode::Plan, Some(&fake), &mut audit)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn check_then_apply_refresh_with_etag_304_pin_and_stale_failures() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let mut fake = Fake::new();
    let mut audit = Vec::new();
    let refs = [url(None)];
    let result = run(&store, &refs, Mode::Apply, Some(&fake), &mut audit)
        .await
        .unwrap();
    assert_eq!(result.len(), 1);
    let old = store.load_lock().unwrap();
    fake.body = Ok(None);
    let result = run(&store, &refs, Mode::Refresh, Some(&fake), &mut audit)
        .await
        .unwrap();
    assert_eq!(result[0].outcome, Outcome::Unchanged);
    assert_eq!(fake.calls.borrow()[1].1.as_deref(), Some("\"v1\""));
    fake.body = Err("offline".into());
    assert!(
        run(&store, &refs, Mode::Refresh, Some(&fake), &mut audit)
            .await
            .is_err()
    );
    assert_eq!(audit.last().unwrap().outcome, Outcome::Stale);
    assert_eq!(audit.last().unwrap().trace.len(), 1);
    let new = [SVG, b" "].concat();
    fake.body = Ok(Some(new.clone()));
    assert!(
        run(
            &store,
            &[url(Some(hash(SVG)))],
            Mode::Refresh,
            Some(&fake),
            &mut audit
        )
        .await
        .is_err()
    );
    assert!(
        audit
            .last()
            .unwrap()
            .reason
            .as_ref()
            .unwrap()
            .contains("pin")
    );
    let change = run(&store, &refs, Mode::CheckRefresh, Some(&fake), &mut audit)
        .await
        .unwrap();
    assert_eq!(change[0].before.unwrap().hash, hash(SVG));
    assert_eq!(change[0].after.unwrap().hash, hash(&new));
    assert_eq!(store.load_lock().unwrap(), old);
    assert!(store.read(hash(&new)).is_err());
    run(&store, &refs, Mode::Refresh, Some(&fake), &mut audit)
        .await
        .unwrap();
    assert_eq!(
        store
            .load_lock()
            .unwrap()
            .entries
            .values()
            .next()
            .unwrap()
            .sha256,
        hash(&new)
    );
    assert_eq!(store.read(hash(SVG)).unwrap(), SVG);
}

#[tokio::test]
async fn one_invalid_consumer_prevents_the_entire_lock_update() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let fake = Fake::new();
    let mut audit = Vec::new();
    let wrong = AssetHash::from_digest([3; 32]);
    let before = store.load_lock().unwrap();
    let mut sound = url(None);
    sound.kind = AssetKind::Sound;
    for bad in [
        sound,
        url(Some(wrong)),
        Request {
            source: AssetRef::Hash { asset: wrong },
            kind: AssetKind::Icon,
        },
    ] {
        assert!(
            run(
                &store,
                &[url(None), bad],
                Mode::Apply,
                Some(&fake),
                &mut audit
            )
            .await
            .is_err()
        );
        assert_eq!(store.load_lock().unwrap(), before);
        assert!(audit.last().unwrap().reason.is_some());
    }
}
