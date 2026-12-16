//! Downloads and starts real servers; run by hand:
//! `cargo test -p eternal-localserver --test live -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use eternal_localserver::process::{LaunchSpec, ServerProcess, Status};
use eternal_localserver::{Cache, ServerKind, catalog, java};

fn start(kind: ServerKind) {
    let root = std::env::var("ETERNAL_LIVE_CACHE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("eternal-live-cache"));
    let cache = Cache::new(root);
    let versions = catalog::versions(kind).expect("versions");
    let version = versions.first().cloned().expect("a version");
    eprintln!("{kind}: versions {:?}", &versions[..versions.len().min(5)]);
    let artifact = catalog::artifact(kind, &version).expect("artifact");
    let file = cache.server_dir(kind, &version).join(&artifact.file_name);
    if !file.is_file() {
        eternal_localserver::download(
            &artifact.url,
            &file,
            artifact.sha.as_deref(),
            &mut |_, _| {},
        )
        .expect("server download");
    }
    let java = kind.needs_java().then(|| {
        let major = java::required_major(&version).unwrap_or(java::FALLBACK_MAJOR);
        eprintln!("Java {major}");
        java::find_or_download(&cache, major, &mut |_, _| {}).expect("java")
    });
    let saves = tempfile::tempdir().unwrap();
    let world = saves.path().join("Live");
    std::fs::create_dir_all(&world).unwrap();
    let mut p = ServerProcess::start(&LaunchSpec {
        kind,
        java,
        java_args: vec!["-Xmx2G".into()],
        server_file: file,
        world_dir: world.clone(),
        seed: Some(1),
        game_mode: "creative".into(),
        difficulty: "normal".into(),
        hardcore: false,
        superflat: false,
        generate_structures: true,
        view_distance: 6,
        simulation_distance: 6,
        online_mode: false,
        player: Some((
            "Tester".into(),
            "00000000-0000-0000-0000-000000000001".into(),
        )),
        allow_commands: true,
    })
    .expect("spawn");
    let t = Instant::now();
    loop {
        match p.poll() {
            Status::Ready(port) => {
                eprintln!("{kind} {version} ready on {port} after {:?}", t.elapsed());
                break;
            }
            Status::Exited(why) => panic!("{why}"),
            Status::Starting(_) => {}
        }
        assert!(t.elapsed() < Duration::from_secs(600), "timed out");
        std::thread::sleep(Duration::from_millis(250));
    }
    p.stop(Duration::from_secs(60));
    // The world landed in the save folder, not the server folder.
    assert!(
        world.join("level.dat").is_file(),
        "no level.dat in the save"
    );
}

#[test]
#[ignore]
fn fabric_starts() {
    start(ServerKind::Fabric);
}

#[test]
#[ignore]
fn paper_starts() {
    start(ServerKind::Paper);
}
