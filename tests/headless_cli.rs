//! Exercise the shipped CLI with no display server or Vulkan driver.
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(args: &[&str], path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rust3d"))
        .args(args)
        .arg(path)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("VK_ICD_FILENAMES", "missing-headless-driver.json")
        .output()
        .unwrap()
}

fn report(out: Output, code: i32) -> Value {
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn mission() -> Value {
    json!({
        "title":"Walk test", "objective":"Reach the exit", "success":"Arrived",
        "spawn_eye":[0,1.6,3], "spawn_look_at":[0,1.6,0], "goal":[0,0,0], "goal_radius":0.5
    })
}

fn scene(dir: &Path) {
    fs::write(
        dir.join("scene.re5.json"),
        r#"{"version":1,"assets":[],"actors":[]}"#,
    )
    .unwrap();
}

#[test]
fn cli_replays_movement_and_shots_without_writing_the_project() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Saved game");
    fs::create_dir(&root).unwrap();
    scene(&root);
    let mut game = mission();
    let shot = json!([{"eye_from":[0,1,3],"eye_to":[1,1,3],"look_at":[0,1,0],"seconds":1}]);
    game["intro"] = shot.clone();
    game["outro"] = shot;
    fs::write(root.join("play-course.json"), game.to_string()).unwrap();
    let replay = tmp.path().join("replay.json");
    fs::write(
        &replay,
        r#"{"steps":[{"ticks":1,"skip":true},{"ticks":120,"forward":1}],"expect":"complete"}"#,
    )
    .unwrap();
    let args = ["--headless", "--replay", replay.to_str().unwrap()];
    let a = report(run(&args, &root), 0);
    let b = report(run(&args, &root.join("scene.re5.json")), 0);
    assert_eq!(a, b);
    assert_eq!(a["phase"], "complete");
    assert_eq!(a["transitions"][1]["phase"], "playing");
    assert_eq!(a["transitions"][2]["phase"], "outro");
    assert!(a["feet"][2].as_f64().unwrap().abs() < 0.5);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    assert_eq!(
        fs::read_to_string(root.join("play-course.json")).unwrap(),
        game.to_string()
    );
    fs::write(&replay, r#"{"steps":[{"ticks":2}],"expect":"complete"}"#).unwrap();
    let wrong = report(run(&args, &root), 1);
    assert_eq!(wrong["phase"], "intro");
    assert_eq!(wrong["ok"], false);
}

#[test]
fn cli_runs_real_logic_and_reports_the_executed_nodes() {
    let tmp = tempfile::tempdir().unwrap();
    scene(tmp.path());
    let mut game = mission();
    game["logic"] = json!({"nodes":[
        {"pos":[0,0],"kind":{"type":"interact","center":[0,0,3],"radius":1,"prompt":"Take","once":true},"next":[1,null]},
        {"pos":[220,0],"kind":{"type":"add","points":12},"next":[2,null]},
        {"pos":[440,0],"kind":{"type":"win"},"next":[null,null]}
    ]});
    fs::write(tmp.path().join("play-course.json"), game.to_string()).unwrap();
    let replay = tmp.path().join("action.json");
    fs::write(
        &replay,
        r#"{"steps":[{"ticks":3},{"ticks":20,"interact":true}],"expect":"complete"}"#,
    )
    .unwrap();
    let result = report(
        run(
            &["--headless", "--replay", replay.to_str().unwrap()],
            tmp.path(),
        ),
        0,
    );
    assert_eq!(result["ticks"], 4);
    assert_eq!(result["score"], 12);
    assert_eq!(result["logic_trace"][2]["node"], 2);
    assert!(result["failure"].is_null());
}

#[test]
fn cli_rejects_invalid_requests_without_launching_or_creating_projects() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("missing");
    assert_eq!(report(run(&["--headless"], &missing), 1)["ok"], false);
    assert!(!missing.exists());
    scene(tmp.path());
    let free = report(run(&["--headless", "--ticks", "10"], tmp.path()), 0);
    assert_eq!(free["phase"], "free_play");
    assert_eq!(free["ticks"], 10);
    for args in [
        vec!["--headless", "--play-package"],
        vec!["--ticks", "10"],
        vec!["--headless", "--bake-room"],
    ] {
        assert_eq!(run(&args, tmp.path()).status.code(), Some(2));
    }
    for invalid in [
        r#"{"steps":[{"ticks":108000},{"ticks":1}]}"#,
        r#"{"steps":[{"ticks":3,"forwad":1}]}"#,
        r#"{"steps":[{"ticks":1,"forward":2}]}"#,
    ] {
        let replay = tmp.path().join("bad.json");
        fs::write(&replay, invalid).unwrap();
        let bad = report(
            run(
                &["--headless", "--replay", replay.to_str().unwrap()],
                tmp.path(),
            ),
            1,
        );
        assert!(bad["error"].is_string());
    }
}

#[test]
fn cli_respects_collision_geometry_and_visibility() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("play-course.json"), mission().to_string()).unwrap();
    let replay = root.join("route.json");
    fs::write(
        &replay,
        r#"{"steps":[{"ticks":120,"forward":1}],"expect":"complete"}"#,
    )
    .unwrap();
    for (visible, triangles) in [(true, false), (true, true), (false, true)] {
        // The angled side of the existing stage is closer than its box proxy
        // to the exit. Both must block, while hiding the actor removes it.
        let scene = json!({
            "version":1,
            "assets":[{"name":"Stage","file":"starter-stage-v1","builtin":"stage"}],
            "actors":[{"name":"Obstacle","asset":0,"position":[0,1.2,-23.5],"rotation":[0,0,0],
                "scale":1,"visible":visible,"physics":{"enabled":false,"play_mesh":triangles}}]
        });
        fs::write(root.join("scene.re5.json"), scene.to_string()).unwrap();
        let a = report(
            run(&["--headless", "--replay", replay.to_str().unwrap()], root),
            i32::from(visible),
        );
        if visible {
            assert_eq!(a["phase"], "playing");
            assert_eq!(a["ticks"], 120);
            assert_eq!(a["feet"][2].as_f64().unwrap() < 1.7, triangles);
        } else {
            assert_eq!(a["phase"], "complete");
            assert!(a["ticks"].as_u64().unwrap() < 60);
        }
    }
}

#[test]
fn cli_handoff_keeps_input_locked_until_play_or_skip() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    scene(root);
    let mut game = mission();
    game["intro"] =
        json!([{"eye_from":[4,1.6,3],"eye_to":[4,1.6,3],"look_at":[4,1.6,0],"seconds":0.25}]);
    game["intro_blend_seconds"] = json!(0.5);
    fs::write(root.join("play-course.json"), game.to_string()).unwrap();
    let sample = |ticks, skip| {
        let path = root.join("input.json");
        let script = json!({"steps":[{"ticks":ticks,"forward":1,"skip":skip}]});
        fs::write(&path, script.to_string()).unwrap();
        report(
            run(&["--headless", "--replay", path.to_str().unwrap()], root),
            0,
        )
    };
    let mid = sample(30, false);
    assert_eq!(mid["phase"], "intro");
    assert_eq!(mid["feet"][2], 3.0);
    assert!((mid["camera"]["eye"][0].as_f64().unwrap() - 2.).abs() < 0.001);
    let skip = sample(1, true);
    assert_eq!(skip["phase"], "playing");
    let end = sample(45, false);
    assert_eq!(end["phase"], "playing");
    assert_eq!(end["camera"], skip["camera"]);
    assert_eq!(end["feet"], skip["feet"]);
    assert!(sample(48, false)["feet"][2].as_f64().unwrap() < 3.);
}

#[test]
fn cli_checks_camera_clearance_and_timing_for_curved_and_blocked_handoffs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut course = mission();
    course["intro"] =
        json!([{"eye_from":[0,1.6,-3],"eye_to":[0,1.6,-3],"look_at":[0,1.6,-5],"seconds":0.25,"fov_deg":[70,25]}]);
    course["intro_blend_seconds"] = json!(0.5);
    let sample = |visible: bool,
                  triangles: bool,
                  height: f32,
                  control: Option<f32>,
                  ticks: &str| {
        let scene = json!({
            "version":1,
            "assets":[{"name":"Stage","file":"starter-stage-v1","builtin":"stage"}],
            "actors":[{"name":"Obstacle","asset":0,"position":[0,height,-0.7],"rotation":[0,0,0],
                "scale":0.06,"visible":visible,"physics":{"enabled":false,"play_mesh":triangles}}]
        });
        let mut draft = course.clone();
        if let Some(y) = control {
            draft["intro_blend_control"] = json!([0, y, 0]);
        }
        fs::write(root.join("scene.re5.json"), scene.to_string()).unwrap();
        fs::write(root.join("play-course.json"), draft.to_string()).unwrap();
        report(run(&["--headless", "--ticks", ticks], root), 0)
    };
    for triangles in [false, true] {
        let blocked = sample(true, triangles, 1.65, None, "30");
        assert_eq!(blocked["camera"]["blend_blocked"], true, "{blocked}");
        assert_eq!(blocked["camera"]["eye"][2], -3.);
        assert_eq!(blocked["phase"], "intro");
        assert_eq!(blocked["camera"]["fov_deg"], 25.);
        // The centre ray misses this slab; the 8 cm clearance still catches it.
        assert_eq!(
            sample(true, triangles, 1.735, None, "30")["camera"]["blend_blocked"],
            true
        );
        let clear = sample(false, triangles, 1.65, None, "30");
        assert_eq!(clear["camera"]["blend_blocked"], false);
        assert!(clear["camera"]["eye"][2].as_f64().unwrap().abs() < 0.001);
        let arc = sample(true, triangles, 1.65, Some(3.6), "30");
        assert_eq!(arc["camera"]["blend_blocked"], false);
        assert!((arc["camera"]["eye"][1].as_f64().unwrap() - 2.6).abs() < 0.001);
        assert_eq!(arc["feet"], blocked["feet"]);
        assert_eq!(arc["camera"]["fov_deg"], clear["camera"]["fov_deg"]);
        assert!((25.0..45.0).contains(&arc["camera"]["fov_deg"].as_f64().unwrap()));
        // A clear straight line does not imply that the arc is clear.
        assert_eq!(
            sample(true, triangles, 2.64, Some(3.6), "30")["camera"]["blend_blocked"],
            true
        );
        let cut = sample(true, triangles, 1.65, None, "45");
        let smooth = sample(true, triangles, 1.65, Some(3.6), "45");
        assert_eq!(cut["phase"], "playing");
        assert_eq!(cut["camera"]["fov_deg"], 45.);
        assert_eq!(smooth["camera"]["fov_deg"], 45.);
        assert_eq!(cut["transitions"], smooth["transitions"]);
        assert_eq!(cut["camera"]["eye"], smooth["camera"]["eye"]);
    }
}

#[test]
fn cli_samples_optical_zoom_then_blends_back_to_project_lens() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    scene(root);
    let mut game = mission();
    game["intro"] = json!([{
        "eye_from":[4,1.6,3],"eye_to":[2,1.6,3],"look_at":[0,1.6,0],
        "seconds":0.5,"fov_deg":[90,30]
    }]);
    game["intro_blend_seconds"] = json!(0.5);
    fs::write(root.join("play-course.json"), game.to_string()).unwrap();
    let settings = json!({
        "realtime":true,"temporal_aa":false,"occlusion":false,"fov":60,
        "exposure":0,"filmic":true,"aces_sdr":true,"contrast":1,"saturation":1
    });
    fs::write(root.join("project-settings.re5.json"), settings.to_string()).unwrap();
    let lens = |ticks| {
        let r = report(run(&["--headless", "--ticks", ticks], root), 0);
        r["camera"]["fov_deg"].as_f64().unwrap()
    };
    let scale = |deg: f64| (deg.to_radians() * 0.5).tan().recip();
    assert!((scale(lens("15")) - (scale(90.) + scale(30.)) / 2.).abs() < 1e-5);
    assert!((lens("30") - 30.).abs() < 1e-4);
    assert!((scale(lens("45")) - (scale(30.) + scale(60.)) / 2.).abs() < 1e-5);
    assert_eq!(lens("60"), 60.);
}
