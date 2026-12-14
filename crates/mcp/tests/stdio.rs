use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};
use tokio::process::Command;
use vsplit_core::{
    AudioBuffer, CACHE_DIR_ENV, ModelId, OFFLINE_ENV, OutputFormat, SampleRate, Stem, Tags,
    model_info, write_stem,
};
use vsplit_mcp::ALLOWED_DIRS_ENV;

const MODEL: &str = "spleeter-2stems";

type Client = RunningService<RoleClient, ()>;

/// Fresh, empty model cache directory for one test.
fn empty_cache(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vsplit-mcp-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Cache in which `MODEL` counts as installed (the marker holds the manifest checksum).
fn cache_with_model(name: &str) -> PathBuf {
    let dir = empty_cache(name);
    let model = model_info(&ModelId::new(MODEL).unwrap()).unwrap();
    std::fs::create_dir_all(dir.join(MODEL)).unwrap();
    std::fs::write(dir.join(MODEL).join(".sha256"), model.sha256).unwrap();
    dir
}

async fn start(cache: &Path, offline: bool) -> Client {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vsplit-mcp"));
    cmd.env(CACHE_DIR_ENV, cache)
        .env(ALLOWED_DIRS_ENV, cache)
        .env(OFFLINE_ENV, if offline { "1" } else { "0" });
    ().serve(TokioChildProcess::new(cmd).unwrap())
        .await
        .unwrap()
}

async fn call(client: &Client, tool: &'static str, args: Value) -> CallToolResult {
    let Value::Object(args) = args else {
        panic!("arguments must be an object")
    };
    client
        .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
        .await
        .unwrap()
}

fn text(result: &CallToolResult) -> String {
    serde_json::to_string(&result.content).unwrap()
}

#[tokio::test]
async fn lists_every_tool_with_description_and_parameter_schema() {
    let client = start(&empty_cache("tools"), true).await;
    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<_> = tools.iter().map(|t| t.name.to_string()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "activity_regions",
            "align_offset",
            "analyze_audio",
            "band_energy",
            "batch_cancel",
            "batch_retry_failed",
            "batch_status",
            "batch_submit",
            "benchmark_model",
            "bleed_report",
            "cancel_job",
            "compare_to_reference",
            "convert_audio",
            "detect_clicks",
            "doctor",
            "download_model",
            "estimate_job",
            "export_regions",
            "fade_edges",
            "import_model",
            "invert_polarity",
            "job_status",
            "list_models",
            "list_output_formats",
            "list_pipelines",
            "list_runs",
            "list_stems",
            "loudness_timeline",
            "measure_levels",
            "mid_side",
            "mix_stems",
            "normalize_file",
            "null_test",
            "pause_job",
            "pipeline_run",
            "pipeline_validate",
            "recommend_preset",
            "remap_channels",
            "remove_dc",
            "resume_job",
            "select_model",
            "separate_ensemble",
            "separate_file",
            "separate_preview",
            "shift_audio",
            "spectral_cutoff",
            "stereo_report",
            "trim_silence",
            "wait_job",
            "waveform_peaks"
        ]
    );
    for tool in &tools {
        assert!(tool.description.as_deref().is_some_and(|d| !d.is_empty()));
        assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
    }
    let download = tools.iter().find(|t| t.name == "download_model").unwrap();
    assert_eq!(download.input_schema["required"], json!(["model"]));
    client.cancel().await.unwrap();
}

/// Tool names after "MCP `" in the "implemented" rows of the feature reference:
/// backticked names up to the next "CLI", ";" or "|", parenthesized parameters skipped.
fn documented_tools(doc: &str) -> BTreeSet<String> {
    let mut tools = BTreeSet::new();
    for line in doc.lines().filter(|l| l.contains("implemented")) {
        for (start, _) in line.match_indices("MCP `") {
            let rest = &line[start + 4..];
            let end = ["CLI", ";", "|"]
                .iter()
                .filter_map(|stop| rest.find(stop))
                .min()
                .unwrap_or(rest.len());
            let mut depth = 0;
            let outside: String = rest[..end]
                .chars()
                .filter(|&c| {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    depth == 0 && c != ')'
                })
                .collect();
            tools.extend(outside.split('`').skip(1).step_by(2).map(str::to_owned));
        }
    }
    tools
}

#[tokio::test]
async fn feature_reference_and_server_list_the_same_tools() {
    let doc = include_str!("../../../docs/feature-reference.md");
    let documented = documented_tools(doc);
    let client = start(&empty_cache("doc-tools"), true).await;
    let served: BTreeSet<String> = client
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    client.cancel().await.unwrap();
    let missing: Vec<_> = documented.difference(&served).collect();
    assert!(missing.is_empty(), "documented but not served: {missing:?}");
    let undocumented: Vec<_> = served.difference(&documented).collect();
    assert!(
        undocumented.is_empty(),
        "served but not in docs/feature-reference.md: {undocumented:?}"
    );
}

#[tokio::test]
async fn list_models_reports_license_commercial_use_and_installation() {
    let client = start(&cache_with_model("list"), true).await;
    let result = call(&client, "list_models", json!({})).await;
    let out = result.structured_content.unwrap();
    assert_eq!(out["default"], MODEL);
    let model = &out["models"][0];
    assert_eq!(model["id"], MODEL);
    assert_eq!(model["license"], "MIT");
    assert_eq!(model["commercial_use"], false);
    assert_eq!(model["installed"], true);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn list_pipelines_names_the_missing_models_and_steps() {
    let client = start(&cache_with_model("pipelines"), true).await;
    let result = call(&client, "list_pipelines", json!({})).await;
    let out = result.structured_content.unwrap();
    let lead = &out["pipelines"][0];
    assert_eq!(lead["id"], "lead_backing");
    assert_eq!(lead["missing_models"], json!([]));
    assert_eq!(lead["unavailable_steps"], json!(["lead_backing"]));
    assert_eq!(lead["pipeline"]["steps"][0]["model"], MODEL);
    let split = &out["pipelines"][2];
    assert_eq!(split["missing_models"], json!(["umx-hq"]));
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn installed_htdemucs_is_the_default_until_another_model_is_selected() {
    let dir = cache_with_model("htdemucs-default");
    let htdemucs = model_info(&ModelId::new("htdemucs").unwrap()).unwrap();
    std::fs::create_dir_all(dir.join("htdemucs")).unwrap();
    std::fs::write(dir.join("htdemucs").join(".sha256"), htdemucs.sha256).unwrap();
    let client = start(&dir, true).await;
    let list = call(&client, "list_models", json!({})).await;
    assert_eq!(list.structured_content.unwrap()["default"], "htdemucs");
    call(&client, "select_model", json!({ "model": MODEL })).await;
    let list = call(&client, "list_models", json!({})).await;
    assert_eq!(list.structured_content.unwrap()["default"], MODEL);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn list_stems_per_model() {
    let client = start(&empty_cache("stems"), true).await;
    let one = call(&client, "list_stems", json!({ "model": MODEL })).await;
    assert_eq!(
        one.structured_content.unwrap(),
        json!({ "models": [{ "id": MODEL, "stems": ["vocals", "instrumental"] }] })
    );
    let all = call(&client, "list_stems", json!({})).await;
    assert_eq!(all.structured_content.unwrap()["models"][0]["id"], MODEL);
    let alias = json!({ "instrumental": "residual" });
    let htdemucs = call(&client, "list_stems", json!({ "model": "htdemucs" })).await;
    assert_eq!(
        htdemucs.structured_content.unwrap()["models"][0]["stem_aliases"],
        alias
    );
    let list = call(&client, "list_models", json!({}))
        .await
        .structured_content;
    let models = list.unwrap()["models"].as_array().unwrap().clone();
    let htdemucs = models.iter().find(|m| m["id"] == "htdemucs").unwrap();
    assert_eq!(htdemucs["stem_aliases"], alias);
    let unknown = call(&client, "list_stems", json!({ "model": "nope" })).await;
    assert_eq!(unknown.is_error, Some(true));
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn download_model_reuses_installed_model_and_respects_offline_mode() {
    let cache = cache_with_model("download");
    let client = start(&cache, true).await;
    let ok = call(&client, "download_model", json!({ "model": MODEL })).await;
    assert_ne!(ok.is_error, Some(true), "{}", text(&ok));
    let out = ok.structured_content.unwrap();
    assert_eq!(out["installed"], true);
    assert_eq!(
        PathBuf::from(out["path"].as_str().unwrap()),
        cache.join(MODEL)
    );
    client.cancel().await.unwrap();

    let client = start(&empty_cache("download-offline"), true).await;
    let offline = call(&client, "download_model", json!({ "model": MODEL })).await;
    assert_eq!(offline.is_error, Some(true));
    assert!(text(&offline).contains("offline"), "{}", text(&offline));
    let bad = call(&client, "download_model", json!({ "model": "../evil" })).await;
    assert_eq!(bad.is_error, Some(true));
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn import_model_checks_path_and_checksum_and_download_points_to_it() {
    let cache = empty_cache("import");
    let file = cache.join("umx-hq.onnx");
    std::fs::write(&file, b"not the export").unwrap();
    let client = start(&cache, true).await;

    let download = call(&client, "download_model", json!({ "model": "umx-hq" })).await;
    assert_eq!(download.is_error, Some(true));
    assert!(
        text(&download).contains("import_required"),
        "{}",
        text(&download)
    );

    let args = json!({ "model": "umx-hq", "path": file });
    let wrong = call(&client, "import_model", args).await;
    assert_eq!(wrong.is_error, Some(true));
    assert!(text(&wrong).contains("checksum"), "{}", text(&wrong));

    let outside = std::env::temp_dir().join("vsplit-mcp-import-outside.onnx");
    std::fs::write(&outside, b"x").unwrap();
    let args = json!({ "model": "umx-hq", "path": outside });
    let denied = call(&client, "import_model", args).await;
    assert!(
        text(&denied).contains("path_not_allowed"),
        "{}",
        text(&denied)
    );
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn import_model_needs_accept_license_for_research_only_weights() {
    let cache = empty_cache("import-license");
    let file = cache.join("htdemucs.onnx");
    std::fs::write(&file, b"not the export").unwrap();
    let client = start(&cache, true).await;

    let refused = call(
        &client,
        "import_model",
        json!({ "model": "htdemucs", "path": file }),
    )
    .await;
    assert_eq!(refused.is_error, Some(true));
    assert!(
        text(&refused).contains("license_not_accepted"),
        "{}",
        text(&refused)
    );

    let args = json!({ "model": "htdemucs", "path": file, "accept_license": true });
    let accepted = call(&client, "import_model", args).await;
    assert!(text(&accepted).contains("checksum"), "{}", text(&accepted));
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn select_model_sets_the_default_for_this_session() {
    let client = start(&empty_cache("select"), true).await;
    let unknown = call(&client, "select_model", json!({ "model": "nope" })).await;
    assert_eq!(unknown.is_error, Some(true));
    assert!(
        text(&unknown).contains("unknown model"),
        "{}",
        text(&unknown)
    );

    let ok = call(&client, "select_model", json!({ "model": MODEL })).await;
    assert_eq!(ok.structured_content.unwrap()["default"], MODEL);
    let list = call(&client, "list_models", json!({})).await;
    assert_eq!(list.structured_content.unwrap()["default"], MODEL);
    client.cancel().await.unwrap();
}

#[tokio::test]
#[ignore = "downloads the real model (about 40 MB)"]
async fn download_model_installs_and_verifies_over_https() {
    let cache = empty_cache("download-online");
    let client = start(&cache, false).await;
    let ok = call(&client, "download_model", json!({ "model": MODEL })).await;
    assert_ne!(ok.is_error, Some(true), "{}", text(&ok));
    let list = call(&client, "list_models", json!({})).await;
    assert_eq!(
        list.structured_content.unwrap()["models"][0]["installed"],
        true
    );
    client.cancel().await.unwrap();
}

#[tokio::test]
#[ignore = "downloads the real model (about 40 MB)"]
async fn separate_file_splits_a_file_with_the_real_model() {
    let cache = empty_cache("separate-online");
    let rate = 44_100;
    let tone = (0..rate)
        .map(|i| (i as f32 * 0.05).sin() * 0.3)
        .collect::<Vec<_>>();
    let audio = AudioBuffer::new(SampleRate::new(rate as u32).unwrap(), vec![tone; 2]).unwrap();
    let input = write_stem(
        &audio,
        &cache.join("song.wav"),
        Stem::Vocals,
        OutputFormat::Wav16,
        &Tags::default(),
        &cache,
        true,
    )
    .unwrap();
    let client = start(&cache, false).await;
    let started = call(
        &client,
        "separate_file",
        json!({ "input": input, "out_dir": cache }),
    )
    .await;
    let job_id = started.structured_content.unwrap()["job_id"].clone();
    let done = call(&client, "wait_job", json!({ "job_id": job_id })).await;
    let done = done.structured_content.unwrap();
    assert_eq!(done["state"], "done", "{done}");
    for output in done["outputs"].as_array().unwrap() {
        assert!(Path::new(output.as_str().unwrap()).is_file(), "{output}");
    }
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn doctor_reports_the_machine_and_errors_carry_code_and_hint() {
    let cache = cache_with_model("doctor");
    let client = start(&cache, true).await;
    let result = call(&client, "doctor", json!({})).await;
    assert_ne!(result.is_error, Some(true), "{}", text(&result));
    let report = result.structured_content.unwrap();
    assert_eq!(report["models"][0]["state"], "installed");
    assert_eq!(report["providers"][0]["name"], "cpu");
    let dirs: Vec<PathBuf> = report["dirs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| PathBuf::from(d["path"].as_str().unwrap()))
        .collect();
    assert_eq!(dirs[0], cache);
    assert_eq!(dirs.len(), 2, "cache and the allowed directory");

    let unknown = call(&client, "select_model", json!({ "model": "nope" })).await;
    assert_eq!(unknown.is_error, Some(true));
    let error = unknown.structured_content.unwrap();
    assert_eq!(error["code"], "unknown_model");
    assert!(error["message"].as_str().unwrap().contains("nope"));
    assert!(error["hint"].as_str().unwrap().contains("list_models"));
    client.cancel().await.unwrap();
}
