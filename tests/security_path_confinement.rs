//! Security regression tests for workspace path confinement and atomic writes.

use locus_engine::mcp::handle_json_rpc_message;
use locus_engine::path_guard;
use locus_engine::tx::{ShadowBuffer, WorkspaceTransaction};
use locus_engine::types::Language;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "locus_sec_{}_{}_{}",
            label,
            std::process::id(),
            nanos
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct WorkspaceEnvGuard {
    _lock: MutexGuard<'static, ()>,
    prev: Option<std::ffi::OsString>,
    root: TempDirGuard,
    outside: TempDirGuard,
}

impl WorkspaceEnvGuard {
    fn new(label: &str) -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("LOCUS_WORKSPACE_ROOT");
        let root = TempDirGuard::new(&format!("{}_root", label));
        let outside = TempDirGuard::new(&format!("{}_outside", label));
        std::env::set_var("LOCUS_WORKSPACE_ROOT", root.path());
        Self {
            _lock: lock,
            prev,
            root,
            outside,
        }
    }

    fn root(&self) -> &Path {
        self.root.path()
    }

    fn outside(&self) -> &Path {
        self.outside.path()
    }
}

impl Drop for WorkspaceEnvGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("LOCUS_WORKSPACE_ROOT", v),
            None => std::env::remove_var("LOCUS_WORKSPACE_ROOT"),
        }
    }
}

fn call_tool(name: &str, arguments: Value) -> (bool, String) {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments
        }
    });
    let resp_str = handle_json_rpc_message(&req.to_string()).expect("MCP response expected");
    let resp: Value = serde_json::from_str(&resp_str).expect("valid JSON-RPC response");
    let is_error = resp["result"]["isError"].as_bool().unwrap_or(false);
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string();
    (is_error, text)
}

#[test]
fn test_parent_traversal_blocked_across_read_patch_and_tx() {
    let env = WorkspaceEnvGuard::new("traversal");
    let outside_file = env.outside().join("secret.rs");
    fs::write(&outside_file, "pub fn secret() -> i32 { 7 }\n").expect("write outside file");

    let rel_escape = format!(
        "../{}/secret.rs",
        env.outside()
            .file_name()
            .expect("outside dir name")
            .to_string_lossy()
    );

    // check_safety
    let (err, msg) = call_tool("check_safety", json!({ "path": rel_escape }));
    assert!(err, "check_safety must reject '../' escape: {}", msg);

    // verified_patch
    let (err, msg) = call_tool(
        "verified_patch",
        json!({
            "file_path": rel_escape,
            "symbol": "secret",
            "new_code": "pub fn secret() -> i32 { 9 }"
        }),
    );
    assert!(err, "verified_patch must reject '../' escape: {}", msg);
    assert_eq!(
        fs::read_to_string(&outside_file).expect("read outside"),
        "pub fn secret() -> i32 { 7 }\n"
    );

    // Additional read tools
    for (tool, arg_key) in [
        ("index_graph", "path"),
        ("prepare_context", "target_file"),
        ("trace_taint_flow", "file_path"),
        ("audit_taint_path", "file_path"),
        ("verify_proof", "path"),
        ("explain_violation", "path"),
        ("check_safety_all", "path"),
        ("hybrid_search", "path"),
    ] {
        let mut args = serde_json::Map::new();
        args.insert(arg_key.to_string(), json!(rel_escape));
        if tool == "hybrid_search" {
            args.insert("query".to_string(), json!("secret"));
        }
        let (err, msg) = call_tool(tool, Value::Object(args));
        assert!(err, "{} must reject '../' escape: {}", tool, msg);
    }

    // stage_tx via MCP
    let (_err, begin_text) = call_tool("begin_tx", json!({}));
    let begin_val: Value = serde_json::from_str(&begin_text).expect("valid begin_tx JSON");
    let tx_id = begin_val["tx_id"].as_str().expect("tx_id").to_string();

    let (err, msg) = call_tool(
        "stage_tx",
        json!({
            "tx_id": tx_id,
            "file_path": rel_escape,
            "content": "pub fn pwn() -> i32 { 0 }",
            "language": "rust"
        }),
    );
    assert!(err, "stage_tx must reject '../' escape: {}", msg);

    // Direct WorkspaceTransaction::stage_file
    let mut tx = WorkspaceTransaction::begin();
    assert!(tx
        .stage_file(&rel_escape, "pub fn pwn() -> i32 { 0 }", Language::Rust)
        .is_err());

    // Direct commit_tx on clean empty tx does not write outside file
    let (err, commit_text) = call_tool("commit_tx", json!({ "tx_id": tx_id }));
    assert!(!err, "empty commit should succeed: {}", commit_text);
    assert_eq!(
        fs::read_to_string(&outside_file).expect("read outside"),
        "pub fn secret() -> i32 { 7 }\n"
    );
}

#[test]
fn test_absolute_outside_paths_and_sibling_prefix_blocked() {
    let env = WorkspaceEnvGuard::new("abs_outside");
    let outside_file = env.outside().join("target.rs");
    fs::write(&outside_file, "pub fn untouched() -> i32 { 1 }\n").expect("write outside");
    let outside_str = outside_file.to_string_lossy().to_string();

    let (err, msg) = call_tool("check_safety", json!({ "path": outside_str }));
    assert!(err, "check_safety must block outside abs path: {}", msg);

    let (err, msg) = call_tool("check_safety", json!({ "path": "/etc/passwd" }));
    assert!(err, "check_safety must block /etc/passwd: {}", msg);

    let (err, msg) = call_tool(
        "check_safety_all",
        json!({
            "code": "pub fn ok() -> i32 { 1 }",
            "baseline_path": outside_str
        }),
    );
    assert!(
        err,
        "check_safety_all baseline_path must block outside path: {}",
        msg
    );

    let (err, msg) = call_tool(
        "verified_patch",
        json!({
            "file_path": outside_str,
            "symbol": "untouched",
            "new_code": "pub fn untouched() -> i32 { 2 }"
        }),
    );
    assert!(err, "verified_patch must block outside abs path: {}", msg);

    // Sibling prefix attack: /tmp/<root>_evil/secret.rs must NOT match /tmp/<root>
    let sibling_dir = PathBuf::from(format!("{}_evil", env.root().display()));
    let _sibling_cleanup = TempDirGuard::new("sibling_dummy");
    let _ = fs::remove_dir_all(&sibling_dir);
    fs::create_dir_all(&sibling_dir).expect("create sibling dir");
    let sibling_file = sibling_dir.join("secret.rs");
    fs::write(&sibling_file, "pub fn sibling() -> i32 { 3 }\n").expect("write sibling");
    let res = path_guard::resolve_existing_in_root(env.root(), &sibling_file.to_string_lossy());
    let _ = fs::remove_dir_all(&sibling_dir);
    assert!(res.is_err(), "sibling prefix path must be rejected");
}

#[cfg(unix)]
#[test]
fn test_symlink_escapes_blocked_for_read_and_write() {
    use std::os::unix::fs::symlink;

    let env = WorkspaceEnvGuard::new("symlink");
    let outside_file = env.outside().join("outside.rs");
    fs::write(&outside_file, "pub fn outside() -> i32 { 42 }\n").expect("write outside");

    // 1. File symlink escaping root
    let link_file = env.root().join("escape_link.rs");
    symlink(&outside_file, &link_file).expect("create file symlink");

    let (err, msg) = call_tool("check_safety", json!({ "path": "escape_link.rs" }));
    assert!(err, "check_safety must reject escaping symlink: {}", msg);

    let (err, msg) = call_tool(
        "verified_patch",
        json!({
            "file_path": "escape_link.rs",
            "symbol": "outside",
            "new_code": "pub fn outside() -> i32 { 99 }"
        }),
    );
    assert!(err, "verified_patch must reject escaping symlink: {}", msg);
    assert_eq!(
        fs::read_to_string(&outside_file).expect("read outside"),
        "pub fn outside() -> i32 { 42 }\n"
    );

    // 2. Directory symlink escaping root for a new nested file
    let link_dir = env.root().join("escape_dir");
    symlink(env.outside(), &link_dir).expect("create dir symlink");
    assert!(
        path_guard::resolve_write_target_in_root(env.root(), "escape_dir/sub/new.rs").is_err(),
        "new file under escaping dir symlink must be rejected"
    );

    // 3. Dangling symlink pointing outside root
    let dangling_target = env.outside().join("future_pwn.rs");
    let dangling_link = env.root().join("dangling_escape.rs");
    symlink(&dangling_target, &dangling_link).expect("create dangling symlink");
    assert!(
        path_guard::resolve_write_target_in_root(env.root(), "dangling_escape.rs").is_err(),
        "dangling symlink escaping root must be rejected"
    );

    // 4. atomic_write directly rejects writing through a symlink
    assert!(
        path_guard::atomic_write(&link_file, b"pwned").is_err(),
        "atomic_write must refuse to write directly to symlink"
    );
    assert_eq!(
        fs::read_to_string(&outside_file).expect("read outside"),
        "pub fn outside() -> i32 { 42 }\n"
    );
}

#[test]
fn test_empty_and_nul_byte_paths_rejected() {
    let env = WorkspaceEnvGuard::new("empty_nul");
    assert!(path_guard::resolve_existing_in_root(env.root(), "").is_err());
    assert!(path_guard::resolve_write_target_in_root(env.root(), "").is_err());
    assert!(path_guard::resolve_existing_in_root(env.root(), "src/a\0b.rs").is_err());
    assert!(path_guard::resolve_write_target_in_root(env.root(), "src/a\0b.rs").is_err());

    let (err, _msg) = call_tool("check_safety", json!({ "path": "" }));
    assert!(err, "empty path must fail");

    let (err, _msg) = call_tool("check_safety", json!({ "path": "src/a\0b.rs" }));
    assert!(err, "NUL byte path must fail");
}

#[test]
fn test_valid_nested_paths_and_new_file_creation_succeed() {
    let env = WorkspaceEnvGuard::new("valid_nested");

    // Non-existent nested path via MCP stage_tx + commit_tx
    let (_err, begin_text) = call_tool("begin_tx", json!({}));
    let begin_val: Value = serde_json::from_str(&begin_text).expect("begin json");
    let tx_id = begin_val["tx_id"].as_str().expect("tx_id").to_string();

    let (err, msg) = call_tool(
        "stage_tx",
        json!({
            "tx_id": tx_id,
            "file_path": "nested/deep/math.rs",
            "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
            "language": "rust"
        }),
    );
    assert!(!err, "valid nested stage_tx must succeed: {}", msg);

    let (err, commit_text) = call_tool("commit_tx", json!({ "tx_id": tx_id }));
    assert!(!err, "valid nested commit_tx must succeed: {}", commit_text);
    let committed_path = env.root().join("nested/deep/math.rs");
    assert_eq!(
        fs::read_to_string(&committed_path).expect("read committed"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n"
    );

    // check_safety succeeds on the new file
    let (err, msg) = call_tool("check_safety", json!({ "path": "nested/deep/math.rs" }));
    assert!(
        !err,
        "check_safety on valid nested file must succeed: {}",
        msg
    );

    // verified_patch succeeds and writes atomically
    let (err, msg) = call_tool(
        "verified_patch",
        json!({
            "file_path": "nested/deep/math.rs",
            "symbol": "add",
            "new_code": "pub fn add(a: i32, b: i32) -> i32 { a.wrapping_add(b) }"
        }),
    );
    assert!(
        !err,
        "verified_patch on valid nested file must succeed: {}",
        msg
    );
    assert!(fs::read_to_string(&committed_path)
        .expect("read patched")
        .contains("wrapping_add"));

    // No leftover temp files in directory
    for entry in fs::read_dir(env.root().join("nested/deep")).expect("read_dir") {
        let name = entry
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .to_string();
        assert!(
            !name.starts_with(".locus_tmp_"),
            "leftover temp file found: {}",
            name
        );
    }
}

#[test]
fn test_atomic_write_overwrites_cleanly_and_preserves_permissions() {
    let dir = TempDirGuard::new("atomic_write");
    let target = dir.path().join("script.sh");
    fs::write(&target, b"#!/bin/sh\necho old\n").expect("seed file");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&target).expect("metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&target, perms).expect("chmod 0o755");
    }

    path_guard::atomic_write(&target, b"#!/bin/sh\necho new\n").expect("atomic_write");
    assert_eq!(
        fs::read_to_string(&target).expect("read target"),
        "#!/bin/sh\necho new\n"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&target)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755, "atomic_write must preserve 0o755 permissions");
    }

    // Refuse overwriting a directory
    assert!(path_guard::atomic_write(dir.path(), b"bad").is_err());

    // Confirm no leftover temp files
    let entries: Vec<String> = fs::read_dir(dir.path())
        .expect("read_dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["script.sh".to_string()]);
}

#[test]
fn test_shadow_buffer_rejects_unreadable_and_directory_paths() {
    let env = WorkspaceEnvGuard::new("shadow_unreadable");
    let mut buf = ShadowBuffer::new();

    // Directory path cannot be read as string and must fail instead of returning Ok with None
    let dir_path = env.root().join("some_dir");
    fs::create_dir_all(&dir_path).expect("create dir");
    assert!(
        buf.stage("some_dir", "content", Language::Rust).is_err(),
        "ShadowBuffer::stage must reject a directory instead of treating it as None"
    );

    // Unreadable file (chmod 0o000) check — skip assertion if running as root where reads succeed
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = env.root().join("locked.rs");
        fs::write(&locked, "pub fn locked() -> i32 { 1 }\n").expect("write locked");
        let mut perms = fs::metadata(&locked).expect("metadata").permissions();
        perms.set_mode(0o000);
        fs::set_permissions(&locked, perms).expect("chmod 0o000");

        let is_readable = fs::read_to_string(&locked).is_ok();
        let stage_res = buf.stage("locked.rs", "pub fn new() -> i32 { 2 }", Language::Rust);

        // Restore perms so Drop cleanup succeeds
        let mut restore = fs::metadata(&locked).expect("metadata").permissions();
        restore.set_mode(0o644);
        let _ = fs::set_permissions(&locked, restore);

        if !is_readable {
            assert!(
                stage_res.is_err(),
                "ShadowBuffer::stage must reject unreadable existing file"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn test_commit_revalidates_staged_paths_before_any_disk_write() {
    use std::os::unix::fs::symlink;

    let env = WorkspaceEnvGuard::new("commit_revalidate");
    let good_file = env.root().join("good.rs");
    fs::write(&good_file, "pub fn orig() -> i32 { 1 }\n").expect("write good");

    let mut tx = WorkspaceTransaction::begin();
    tx.stage_file("good.rs", "pub fn updated() -> i32 { 2 }\n", Language::Rust)
        .expect("stage good");
    tx.stage_file(
        "swap_target.rs",
        "pub fn swapped() -> i32 { 3 }\n",
        Language::Rust,
    )
    .expect("stage swap_target");

    // Simulate symlink swap between stage and commit
    let outside_target = env.outside().join("victim.rs");
    fs::write(&outside_target, "pub fn victim() -> i32 { 99 }\n").expect("write victim");
    symlink(&outside_target, env.root().join("swap_target.rs")).expect("create swap symlink");

    let report = tx.commit();
    assert!(
        !report.passed_verification,
        "commit must reject swapped symlink"
    );
    assert!(report.committed_files.is_empty());
    // good.rs must remain untouched because re-validation ran before writing any file
    assert_eq!(
        fs::read_to_string(&good_file).expect("read good"),
        "pub fn orig() -> i32 { 1 }\n"
    );
    assert_eq!(
        fs::read_to_string(&outside_target).expect("read victim"),
        "pub fn victim() -> i32 { 99 }\n"
    );
}
