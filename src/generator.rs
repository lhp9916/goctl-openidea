//! goctl settings, command-line construction, process execution and the
//! data sent to the generator dialogs.

use openidea_plugin::{
    Error, NotificationAction, NotificationLevel, Project, host,
};

pub const OUTPUT_CHANNEL: &str = "Goctl";
pub const PROGRAM: &str = "goctl";

#[derive(Clone, Debug)]
pub struct Settings {
    pub style: String,
    pub template_source: String,
    pub local_template_dir: String,
    pub git_remote: String,
    pub git_branch: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: "gozero".into(),
            template_source: "default".into(),
            local_template_dir: String::new(),
            git_remote: String::new(),
            git_branch: String::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Self::default();
        if let Some(style) = host::setting_string("style") {
            let style = style.trim();
            if !style.is_empty() {
                s.style = style.to_string();
            }
        }
        if let Some(source) = host::setting_string("templateSource") {
            let source = source.trim();
            if matches!(source, "default" | "local" | "git") {
                s.template_source = source.to_string();
            }
        }
        if let Some(value) = host::setting_string("localTemplateDir") {
            s.local_template_dir = value;
        }
        if let Some(value) = host::setting_string("gitRemote") {
            s.git_remote = value;
        }
        if let Some(value) = host::setting_string("gitBranch") {
            s.git_branch = value;
        }
        s
    }
}

pub fn parent_dir(path: &str) -> String {
    let trimmed = path.trim();
    match trimmed.rfind(['/', '\\']) {
        Some(idx) if idx == 0 => trimmed[..1].to_string(),
        Some(idx) => {
            let parent = &trimmed[..idx];
            // Keep "C:" as "C:\" when the file is directly on a drive root.
            if parent.len() == 2 && parent.as_bytes()[1] == b':' {
                format!("{}{}", parent, &trimmed[idx..idx + 1])
            } else {
                parent.to_string()
            }
        }
        None => String::new(),
    }
}

pub fn join_path(dir: &str, child: &str) -> String {
    let dir = dir.trim();
    if dir.is_empty() {
        return child.to_string();
    }
    if dir.ends_with('/') || dir.ends_with('\\') {
        format!("{dir}{child}")
    } else {
        let sep = if dir.contains('\\') && !dir.contains('/') { '\\' } else { '/' };
        format!("{dir}{sep}{child}")
    }
}

pub fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.strip_suffix(".sql").unwrap_or(name).to_string()
}

pub fn template_flags(source: &str, home: &str, remote: &str, branch: &str) -> Vec<String> {
    match source.trim() {
        "local" => {
            let home = home.trim();
            if home.is_empty() {
                Vec::new()
            } else {
                vec!["--home".into(), home.into()]
            }
        }
        "git" => {
            let remote = remote.trim();
            if remote.is_empty() {
                Vec::new()
            } else {
                let mut flags = vec!["--remote".to_string(), remote.to_string()];
                let branch = branch.trim();
                if !branch.is_empty() {
                    flags.push("--branch".into());
                    flags.push(branch.into());
                }
                flags
            }
        }
        _ => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn go_args(
    api_file: &str,
    output_dir: &str,
    style: &str,
    source: &str,
    home: &str,
    remote: &str,
    branch: &str,
) -> Vec<String> {
    let mut args = vec![
        "api".to_string(),
        "go".to_string(),
        "--api".to_string(),
        api_file.to_string(),
        "--dir".to_string(),
        output_dir.trim().to_string(),
    ];
    let style = style.trim();
    if !style.is_empty() && style != "default" {
        args.push("--style".into());
        args.push(style.into());
    }
    args.extend(template_flags(source, home, remote, branch));
    args
}

#[allow(clippy::too_many_arguments)]
pub fn rpc_args(
    proto_file: &str,
    go_out: &str,
    go_grpc_out: &str,
    zrpc_out: &str,
    style: &str,
    source: &str,
    home: &str,
    remote: &str,
    branch: &str,
) -> Vec<String> {
    let mut args = vec!["rpc".to_string(), "protoc".to_string(), proto_file.to_string()];
    let proto_dir = parent_dir(proto_file);
    if !proto_dir.is_empty() {
        args.push(format!("--proto_path={proto_dir}"));
    }
    args.push(format!("--go_out={}", go_out.trim()));
    args.push(format!("--go-grpc_out={}", go_grpc_out.trim()));
    args.push(format!("--zrpc_out={}", zrpc_out.trim()));
    let style = style.trim();
    if !style.is_empty() {
        args.push("--style".into());
        args.push(style.into());
    }
    args.extend(template_flags(source, home, remote, branch));
    args
}

#[allow(clippy::too_many_arguments)]
pub fn model_args(
    sql_file: &str,
    output_dir: &str,
    database: &str,
    cache: bool,
    cache_prefix: &str,
    ignore_columns: &str,
    style: &str,
    source: &str,
    home: &str,
    remote: &str,
    branch: &str,
) -> Vec<String> {
    let mut args = vec![
        "model".to_string(),
        "mysql".to_string(),
        "ddl".to_string(),
        "--src".to_string(),
        sql_file.to_string(),
        "--dir".to_string(),
        output_dir.trim().to_string(),
    ];
    let database = database.trim();
    if !database.is_empty() {
        args.push("--database".into());
        args.push(database.into());
    }
    if cache {
        args.push("--cache".into());
        let prefix = cache_prefix.trim();
        if !prefix.is_empty() {
            args.push("--prefix".into());
            args.push(prefix.into());
        }
    }
    let ignore = ignore_columns.trim();
    if !ignore.is_empty() {
        for column in ignore.split(',') {
            let column = column.trim();
            if !column.is_empty() {
                args.push("--ignore-columns".into());
                args.push(column.into());
            }
        }
    }
    let style = style.trim();
    if !style.is_empty() {
        args.push("--style".into());
        args.push(style.into());
    }
    args.extend(template_flags(source, home, remote, branch));
    args
}

fn common_defaults(defaults: &mut serde_json::Map<String, serde_json::Value>, s: &Settings) {
    defaults.insert("style".into(), s.style.clone().into());
    defaults.insert("templateSource".into(), s.template_source.clone().into());
    defaults.insert("localTemplateDir".into(), s.local_template_dir.clone().into());
    defaults.insert("gitRemote".into(), s.git_remote.clone().into());
    defaults.insert("gitBranch".into(), s.git_branch.clone().into());
}

pub fn dialog_payload(kind: &str, file: &str, s: &Settings) -> serde_json::Value {
    let mut defaults = serde_json::Map::new();
    common_defaults(&mut defaults, s);
    match kind {
        "go" => {
            defaults.insert("outputDir".into(), parent_dir(file).into());
        }
        "rpc" => {
            let parent = parent_dir(file);
            let pb = join_path(&parent, "pb");
            defaults.insert("goOut".into(), pb.clone().into());
            defaults.insert("grpcOut".into(), pb.into());
            defaults.insert("zrpcOut".into(), parent.into());
        }
        "model" => {
            defaults.insert("outputDir".into(), parent_dir(file).into());
            defaults.insert("database".into(), file_stem(file).into());
            defaults.insert("cache".into(), false.into());
            defaults.insert("cachePrefix".into(), "".into());
            defaults.insert("ignoreColumns".into(), "create_time,update_time".into());
        }
        _ => {}
    }
    serde_json::json!({
        "kind": kind,
        "file": file,
        "locale": host::locale(),
        "defaults": serde_json::Value::Object(defaults),
    })
}

fn value_str<'a>(values: &'a serde_json::Value, key: &str) -> &'a str {
    values.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn value_bool(values: &serde_json::Value, key: &str) -> bool {
    match values.get(key) {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s == "true",
        _ => false,
    }
}

/// Build the goctl arguments from the dialog form values.
pub fn args_from_values(kind: &str, file: &str, values: &serde_json::Value) -> Result<Vec<String>, String> {
    let style = value_str(values, "style");
    let source = value_str(values, "templateSource");
    let home = value_str(values, "localTemplateDir");
    let remote = value_str(values, "gitRemote");
    let branch = value_str(values, "gitBranch");
    match kind {
        "go" => {
            let output_dir = value_str(values, "outputDir").trim();
            if output_dir.is_empty() {
                return Err("Output directory cannot be empty.".into());
            }
            Ok(go_args(file, output_dir, style, source, home, remote, branch))
        }
        "rpc" => {
            let go_out = value_str(values, "goOut").trim();
            let grpc_out = value_str(values, "grpcOut").trim();
            let zrpc_out = value_str(values, "zrpcOut").trim();
            if go_out.is_empty() || grpc_out.is_empty() || zrpc_out.is_empty() {
                return Err("--go_out, --go-grpc_out and --zrpc_out cannot be empty.".into());
            }
            Ok(rpc_args(file, go_out, grpc_out, zrpc_out, style, source, home, remote, branch))
        }
        "model" => {
            let output_dir = value_str(values, "outputDir").trim();
            if output_dir.is_empty() {
                return Err("Output directory cannot be empty.".into());
            }
            Ok(model_args(
                file,
                output_dir,
                value_str(values, "database"),
                value_bool(values, "cache"),
                value_str(values, "cachePrefix"),
                value_str(values, "ignoreColumns"),
                style,
                source,
                home,
                remote,
                branch,
            ))
        }
        other => Err(format!("Unknown generator kind '{other}'.")),
    }
}

fn notify_error_with_settings(title: &str, body: &str) {
    let action = NotificationAction::new("Configure Goctl…", "open-permissions");
    if host::notify_with_actions(NotificationLevel::Error, title, body, &[action]).is_err() {
        host::notify(NotificationLevel::Error, title, body);
    }
}

fn append_output(text: &str) {
    let _ = host::output_append(OUTPUT_CHANNEL, text);
}

/// Runs `goctl` with the given arguments, streaming stdout/stderr into the
/// "Goctl" output channel. Returns the process exit code.
pub fn run_goctl(args: &[String], project: Option<&Project>) -> Result<i32, Error> {
    let _ = host::output_clear(OUTPUT_CHANNEL);
    let cmdline = format!("$ goctl {}\n", args.join(" "));
    append_output(&cmdline);
    let _ = host::output_reveal(OUTPUT_CHANNEL);

    let cmd = openidea_plugin::host::Command::new(PROGRAM).args(args.iter());
    let child = match host::start(&cmd, project) {
        Ok(child) => child,
        Err(err) => {
            let message = match &err {
                Error::Denied(cap) => format!(
                    "[ERROR] goctl is not available ({cap}). Approve the goctl executable in Settings › Plugins › Goctl."
                ),
                other => format!("[ERROR] Failed to start goctl: {other}"),
            };
            append_output(&format!("{message}\n"));
            let _ = host::output_reveal(OUTPUT_CHANNEL);
            notify_error_with_settings("Goctl Error", &message);
            return Err(err);
        }
    };

    let task = host::begin_task("Running goctl", true);
    let mut status: Option<i32> = None;
    loop {
        let chunk = match child.wait(200) {
            Ok(chunk) => chunk,
            Err(err) => {
                let _ = child.kill();
                let message = format!("[ERROR] Failed to read goctl output: {err}");
                append_output(&format!("{message}\n"));
                notify_error_with_settings("Goctl Error", &message);
                return Err(err);
            }
        };
        if !chunk.stdout.is_empty() {
            append_output(&chunk.stdout);
        }
        if !chunk.stderr.is_empty() {
            append_output(&chunk.stderr);
        }
        if let Some(code) = chunk.status {
            status = Some(code);
            break;
        }
        if task.is_cancelled() {
            let _ = child.kill();
            append_output("[CANCELLED] goctl was cancelled.\n");
            return Err(Error::Cancelled);
        }
        task.report(0, None, Some("Running goctl"));
    }

    let code = status.unwrap_or(-1);
    if code == 0 {
        append_output("[SUCCESS] goctl exited with code 0.\n");
    } else {
        let message = format!("[FAILED] goctl exited with code {code}.\n");
        append_output(&message);
        let _ = host::output_reveal(OUTPUT_CHANNEL);
        host::notify(
            NotificationLevel::Error,
            "Goctl Failed",
            &format!("goctl exited with code {code}. See the Goctl output window for details."),
        );
    }
    Ok(code)
}

/// Lists remote branches with `git ls-remote --heads <remote>`.
pub fn list_branches(remote: &str) -> Result<Vec<String>, String> {
    let remote = remote.trim();
    if remote.is_empty() {
        return Err("Please enter a remote URL first.".into());
    }
    let args = vec!["ls-remote".to_string(), "--heads".to_string(), remote.to_string()];
    let output = host::run_process("git", &args, None).map_err(|err| match err {
        Error::Denied(cap) => format!(
            "Git is not available ({cap}). Approve the git executable in Settings › Plugins › Goctl."
        ),
        other => format!("Failed to run git: {other}"),
    })?;
    if output.status != Some(0) {
        let detail = output.stderr.trim();
        return Err(if detail.is_empty() {
            format!("git exited with code {:?}.", output.status)
        } else {
            detail.to_string()
        });
    }
    let mut branches = Vec::new();
    for line in output.stdout.lines() {
        if let Some(idx) = line.find("refs/heads/") {
            let branch = line[idx + "refs/heads/".len()..].trim();
            if !branch.is_empty() && !branches.iter().any(|b: &String| b == branch) {
                branches.push(branch.to_string());
            }
        }
    }
    Ok(branches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_go_arguments() {
        let args = go_args(
            "/p/user.api",
            "/p/internal",
            "goZero",
            "git",
            "",
            "https://github.com/zeromicro/go-zero-template.git",
            "main",
        );
        assert_eq!(
            args,
            vec![
                "api",
                "go",
                "--api",
                "/p/user.api",
                "--dir",
                "/p/internal",
                "--style",
                "goZero",
                "--remote",
                "https://github.com/zeromicro/go-zero-template.git",
                "--branch",
                "main",
            ]
        );
    }

    #[test]
    fn builds_rpc_arguments() {
        let args = rpc_args("/p/user.proto", "/p/pb", "/p/pb", "/p", "gozero", "local", "/tpl", "", "");
        assert_eq!(
            args,
            vec![
                "rpc",
                "protoc",
                "/p/user.proto",
                "--proto_path=/p",
                "--go_out=/p/pb",
                "--go-grpc_out=/p/pb",
                "--zrpc_out=/p",
                "--style",
                "gozero",
                "--home",
                "/tpl",
            ]
        );
    }

    #[test]
    fn builds_model_arguments() {
        let args = model_args(
            "/p/user.sql",
            "/p/model",
            "user",
            true,
            "cache:",
            "create_time,update_time",
            "go_zero",
            "default",
            "",
            "",
            "",
        );
        assert_eq!(
            args,
            vec![
                "model",
                "mysql",
                "ddl",
                "--src",
                "/p/user.sql",
                "--dir",
                "/p/model",
                "--database",
                "user",
                "--cache",
                "--prefix",
                "cache:",
                "--ignore-columns",
                "create_time",
                "--ignore-columns",
                "update_time",
                "--style",
                "go_zero",
            ]
        );
    }

    #[test]
    fn computes_dialog_defaults() {
        let _host = openidea_plugin::mock::MockHost::install();
        let s = Settings::default();
        let payload = dialog_payload("rpc", "/p/api/user.proto", &s);
        assert_eq!(payload["defaults"]["goOut"], "/p/api/pb");
        assert_eq!(payload["defaults"]["zrpcOut"], "/p/api");
        let model = dialog_payload("model", "/p/sql/user.sql", &s);
        assert_eq!(model["defaults"]["database"], "user");
        assert_eq!(model["defaults"]["ignoreColumns"], "create_time,update_time");
    }

    #[test]
    fn parent_and_stem_handle_windows_paths() {
        assert_eq!(parent_dir("D:\\src\\api\\user.api"), "D:\\src\\api");
        assert_eq!(parent_dir("D:\\user.api"), "D:\\");
        assert_eq!(parent_dir("/p/user.api"), "/p");
        assert_eq!(file_stem("/p/user.sql"), "user");
        assert_eq!(join_path("D:\\src\\api", "pb"), "D:\\src\\api\\pb");
    }
}
