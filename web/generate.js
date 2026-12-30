(() => {
  "use strict";

  const STRINGS = {
    en: {
      apiFile: "API file:",
      protoFile: "Proto file:",
      sqlFile: "SQL file (--src):",
      outputDir: "Output dir:",
      goOut: "--go_out:",
      grpcOut: "--go-grpc_out:",
      zrpcOut: "--zrpc_out:",
      database: "Database (--database):",
      style: "Style (--style):",
      templateSource: "Template source:",
      builtIn: "Built-in",
      localDir: "Local dir (--home)",
      gitRepo: "Git repo (--remote)",
      homeDir: "Home dir:",
      remote: "Remote:",
      branch: "Branch:",
      fetchBranches: "Fetch Branches",
      fetching: "Fetching…",
      cache: "Enable cache (--cache)",
      cachePrefix: "Cache prefix (--prefix):",
      ignoreColumns: "Ignore columns:",
      ignoreHint: "Comma-separated column names to ignore, e.g. create_time,update_time",
      browse: "Browse…",
      cancel: "Cancel",
      generate: "Generate",
      generating: "Generating…",
      selectFolder: "Select directory",
      missingRemote: "Please enter a remote URL first.",
      noBranches: "No branches found.",
      missingRequired: "Please fill in the required fields.",
      noPending: "No pending Goctl request. Close this dialog and run the command again.",
    },
    zh: {
      apiFile: "API 文件：",
      protoFile: "Proto 文件：",
      sqlFile: "SQL 文件（--src）：",
      outputDir: "输出目录：",
      goOut: "--go_out：",
      grpcOut: "--go-grpc_out：",
      zrpcOut: "--zrpc_out：",
      database: "数据库名（--database）：",
      style: "命名风格（--style）：",
      templateSource: "模板来源：",
      builtIn: "内置",
      localDir: "本地目录（--home）",
      gitRepo: "Git 仓库（--remote）",
      homeDir: "模板目录：",
      remote: "仓库地址：",
      branch: "分支：",
      fetchBranches: "拉取分支",
      fetching: "拉取中…",
      cache: "启用缓存（--cache）",
      cachePrefix: "缓存前缀（--prefix）：",
      ignoreColumns: "忽略字段：",
      ignoreHint: "以英文逗号分隔的字段名，例如 create_time,update_time",
      browse: "浏览…",
      cancel: "取消",
      generate: "生成",
      generating: "生成中…",
      selectFolder: "选择目录",
      missingRemote: "请先输入仓库地址。",
      noBranches: "未找到分支。",
      missingRequired: "请填写必填项。",
      noPending: "没有待处理的 Goctl 请求，请关闭对话框后重新执行命令。",
    },
  };

  const STYLES = ["gozero", "goZero", "go_zero", "GoZero", "GOZERO"];

  const state = {
    t: STRINGS.en,
    kind: null,
    file: "",
    fetching: false,
    submitting: false,
    submitLabel: "Generate",
  };

  const form = document.getElementById("form");
  const fields = document.getElementById("fields");
  const errorBox = document.getElementById("error");
  const cancelBtn = document.getElementById("cancel");
  const submitBtn = document.getElementById("submit");

  function make(tag, attrs, children) {
    const node = document.createElement(tag);
    if (attrs) {
      for (const [key, value] of Object.entries(attrs)) {
        if (value === undefined || value === null || value === false) continue;
        if (key === "text") node.textContent = value;
        else if (key === "className") node.className = value;
        else if (key.startsWith("on") && typeof value === "function") node.addEventListener(key.slice(2), value);
        else if (value === true) node.setAttribute(key, "");
        else node.setAttribute(key, String(value));
      }
    }
    if (children) {
      for (const child of [].concat(children)) {
        if (child === undefined || child === null) continue;
        node.append(child);
      }
    }
    return node;
  }

  function textRow(labelText, name, value, opts = {}) {
    const input = make("input", {
      type: "text",
      name,
      value: value || "",
      readonly: opts.readonly,
      placeholder: opts.placeholder,
      autofocus: opts.autofocus,
      spellcheck: "false",
    });
    if (opts.list) input.setAttribute("list", opts.list);
    const control = make("div", { className: "control" }, [input]);
    if (opts.browse) {
      const button = make("button", {
        type: "button",
        className: "btn",
        text: state.t.browse,
        "data-browse": name,
        onclick: () => browseDir(name, input, button),
      });
      control.append(button);
    }
    const row = make("div", { className: "row" }, [
      make("label", { text: labelText, for: name }),
      control,
    ]);
    input.id = name;
    return { row, input, control };
  }

  function styleRow(value) {
    const listId = "style-options";
    if (!document.getElementById(listId)) {
      const datalist = make("datalist", { id: listId });
      for (const style of STYLES) datalist.append(make("option", { value: style }));
      fields.append(datalist);
    }
    const { row } = textRow(state.t.style, "style", value || "gozero", { list: listId });
    return row;
  }

  function templateSection(defaults) {
    const localInput = make("input", { type: "text", name: "localTemplateDir", value: defaults.localTemplateDir || "", spellcheck: "false" });
    localInput.id = "localTemplateDir";
    const localBrowse = make("button", {
      type: "button",
      className: "btn",
      text: state.t.browse,
      onclick: () => browseDir("localTemplateDir", localInput, localBrowse),
    });
    const localRow = make("div", { className: "row" }, [
      make("label", { text: state.t.homeDir, for: "localTemplateDir" }),
      make("div", { className: "control" }, [localInput, localBrowse]),
    ]);
    const localPanel = make("div", { className: "sub-row", id: "local-panel" }, [make("div"), localRow]);

    const remoteInput = make("input", { type: "text", name: "gitRemote", value: defaults.gitRemote || "", placeholder: "https://github.com/zeromicro/go-zero-template.git", spellcheck: "false" });
    remoteInput.id = "gitRemote";
    const fetchBtn = make("button", {
      type: "button",
      className: "btn",
      text: state.t.fetchBranches,
      "data-fetch": "1",
      onclick: () => fetchBranches(remoteInput, branchInput, fetchBtn),
    });
    const remoteRow = make("div", { className: "row" }, [
      make("label", { text: state.t.remote, for: "gitRemote" }),
      make("div", { className: "control" }, [remoteInput, fetchBtn]),
    ]);
    const branchList = make("datalist", { id: "branch-options" });
    const branchInput = make("input", { type: "text", name: "gitBranch", value: defaults.gitBranch || "", list: "branch-options", spellcheck: "false" });
    branchInput.id = "gitBranch";
    const branchRow = make("div", { className: "row" }, [
      make("label", { text: state.t.branch, for: "gitBranch" }),
      make("div", { className: "control" }, [branchInput]),
    ]);
    const gitPanel = make("div", { className: "sub-row", id: "git-panel" }, [
      make("div"),
      make("div", null, [remoteRow, branchRow, branchList]),
    ]);
    branchList.id = "branch-options";
    gitPanel.append(branchList);

    const radioName = "templateSource";
    const selected = defaults.templateSource || "default";
    const radios = [
      ["default", state.t.builtIn],
      ["local", state.t.localDir],
      ["git", state.t.gitRepo],
    ];
    const radioWrap = make("div", { className: "radios" });
    for (const [value, label] of radios) {
      const input = make("input", { type: "radio", name: radioName, value, checked: selected === value });
      input.addEventListener("change", syncTemplate);
      radioWrap.append(make("label", { className: "radio" }, [input, make("span", { text: label })]));
    }
    function syncTemplate() {
      const current = form.querySelector(`input[name="${radioName}"]:checked`);
      const source = current ? current.value : "default";
      localPanel.hidden = source !== "local";
      gitPanel.hidden = source !== "git";
    }
    syncTemplate();

    const section = make("div", null, [
      make("div", { className: "section-title", text: state.t.templateSource }),
      radioWrap,
      localPanel,
      gitPanel,
    ]);
    return section;
  }

  function render(payload) {
    state.kind = payload.kind;
    state.file = payload.file || "";
    const locale = (payload.locale || navigator.language || "en").toLowerCase();
    state.t = locale.startsWith("zh") ? STRINGS.zh : STRINGS.en;
    cancelBtn.textContent = state.t.cancel;
    submitBtn.textContent = state.t.generate;
    state.submitLabel = state.t.generate;
    submitBtn.disabled = false;
    state.submitting = false;
    hideError();
    fields.replaceChildren();

    const defaults = payload.defaults || {};

    if (payload.kind === "go") {
      fields.append(textRow(state.t.apiFile, "file", payload.file, { readonly: true }).row);
      fields.append(textRow(state.t.outputDir, "outputDir", defaults.outputDir, { browse: true, autofocus: true }).row);
      fields.append(styleRow(defaults.style));
      fields.append(templateSection(defaults));
    } else if (payload.kind === "rpc") {
      fields.append(textRow(state.t.protoFile, "file", payload.file, { readonly: true }).row);
      fields.append(textRow(state.t.goOut, "goOut", defaults.goOut, { browse: true, autofocus: true }).row);
      fields.append(textRow(state.t.grpcOut, "grpcOut", defaults.grpcOut, { browse: true }).row);
      fields.append(textRow(state.t.zrpcOut, "zrpcOut", defaults.zrpcOut, { browse: true }).row);
      fields.append(styleRow(defaults.style));
      fields.append(templateSection(defaults));
    } else if (payload.kind === "model") {
      fields.append(textRow(state.t.sqlFile, "file", payload.file, { readonly: true }).row);
      fields.append(textRow(state.t.outputDir, "outputDir", defaults.outputDir, { browse: true, autofocus: true }).row);
      fields.append(textRow(state.t.database, "database", defaults.database).row);
      const cacheInput = make("input", { type: "checkbox", name: "cache", checked: !!defaults.cache });
      fields.append(
        make("div", { className: "row" }, [
          make("span"),
          make("label", { className: "checkbox" }, [cacheInput, make("span", { text: state.t.cache })]),
        ])
      );
      const prefixInput = make("input", {
        type: "text",
        name: "cachePrefix",
        value: defaults.cachePrefix || "",
        disabled: !defaults.cache,
        spellcheck: "false",
      });
      prefixInput.id = "cachePrefix";
      const prefixRow = make("div", { className: "row" }, [
        make("label", { text: state.t.cachePrefix, for: "cachePrefix" }),
        make("div", { className: "control" }, [prefixInput]),
      ]);
      const syncCache = () => {
        prefixInput.disabled = !cacheInput.checked;
      };
      cacheInput.addEventListener("change", syncCache);
      fields.append(prefixRow);
      fields.append(textRow(state.t.ignoreColumns, "ignoreColumns", defaults.ignoreColumns, { placeholder: "create_time,update_time" }).row);
      const hint = make("div", { className: "hint", text: state.t.ignoreHint });
      fields.append(hint);
      fields.append(styleRow(defaults.style));
      fields.append(templateSection(defaults));
      syncCache();
    }
  }

  function showError(message) {
    if (!message) return;
    errorBox.textContent = message;
    errorBox.hidden = false;
  }

  function hideError() {
    errorBox.textContent = "";
    errorBox.hidden = true;
  }

  function closeDialog() {
    if (window.openidea && window.openidea.dialog && typeof window.openidea.dialog.close === "function") {
      window.openidea.dialog.close();
    }
  }

  function post(message) {
    if (window.openidea && typeof window.openidea.postMessage === "function") {
      window.openidea.postMessage(JSON.stringify(message));
    }
  }

  function browseDir(field, input, button) {
    button.disabled = true;
    post({
      op: "pickDir",
      field,
      initial: input.value || "",
      title: state.t.selectFolder,
    });
  }

  function fetchBranches(remoteInput, branchInput, button) {
    const remote = remoteInput.value.trim();
    if (!remote) {
      showError(state.t.missingRemote);
      return;
    }
    hideError();
    state.fetching = true;
    button.disabled = true;
    button.textContent = state.t.fetching;
    post({ op: "fetchBranches", remote });
  }

  function values() {
    const out = {};
    for (const node of form.querySelectorAll("input[name], select[name]")) {
      if (node.type === "radio") {
        if (node.checked) out[node.name] = node.value;
      } else if (node.type === "checkbox") {
        out[node.name] = node.checked;
      } else {
        out[node.name] = node.value;
      }
    }
    return out;
  }

  function validate(kind, v) {
    if (kind === "go" || kind === "model") {
      if (!v.outputDir || !v.outputDir.trim()) return false;
    }
    if (kind === "rpc") {
      if (!v.goOut || !v.goOut.trim()) return false;
      if (!v.grpcOut || !v.grpcOut.trim()) return false;
      if (!v.zrpcOut || !v.zrpcOut.trim()) return false;
    }
    return true;
  }

  function handleMessage(text) {
    let msg;
    try {
      msg = JSON.parse(text);
    } catch {
      return;
    }
    if (!msg || typeof msg !== "object") return;
    switch (msg.op) {
      case "init":
        render(msg);
        break;
      case "error":
        if (state.submitting) {
          state.submitting = false;
          submitBtn.disabled = false;
          submitBtn.textContent = state.submitLabel;
        }
        showError(msg.message || "");
        break;
      case "done":
        closeDialog();
        break;
      case "pickDirResult": {
        const button = form.querySelector(`[data-browse="${msg.field}"]`);
        if (button) button.disabled = false;
        if (msg.path) {
          const input = form.querySelector(`input[name="${msg.field}"]`);
          if (input) input.value = msg.path;
          hideError();
        } else if (msg.error) {
          showError(msg.error);
        }
        break;
      }
      case "branches": {
        state.fetching = false;
        const button = form.querySelector("[data-fetch]");
        if (button) {
          button.disabled = false;
          button.textContent = state.t.fetchBranches;
        }
        const list = document.getElementById("branch-options");
        if (list) list.replaceChildren();
        if (msg.error) {
          showError(msg.error);
        } else if (!msg.branches || msg.branches.length === 0) {
          showError(state.t.noBranches);
        } else {
          hideError();
          const branchInput = form.querySelector('input[name="gitBranch"]');
          for (const branch of msg.branches) {
            if (list) list.append(make("option", { value: branch }));
          }
          if (branchInput) branchInput.value = msg.branches[0];
        }
        break;
      }
      default:
        break;
    }
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (state.submitting) return;
    const v = values();
    if (!validate(state.kind, v)) {
      showError(state.t.missingRequired);
      return;
    }
    hideError();
    state.submitting = true;
    submitBtn.disabled = true;
    submitBtn.textContent = state.t.generating;
    post({ op: "submit", values: v });
  });

  cancelBtn.addEventListener("click", () => closeDialog());

  if (window.openidea && typeof window.openidea.onMessage === "function") {
    window.openidea.onMessage((text) => handleMessage(text));
  }
  post({ op: "init" });
})();
