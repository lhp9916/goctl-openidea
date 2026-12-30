# Goctl for OpenIDEA

[goctl-intellij](https://github.com/zeromicro/goctl-intellij) 的 OpenIDEA 迁移版：
为 [go-zero](https://go-zero.dev/) 开发提供 `.api` 语言支持，并把 `goctl` 代码生成集成到 IDE 中。

## 功能

### 1. `.api` 语言支持

| 功能 | 说明 |
| --- | --- |
| 语法高亮 | 关键字、HTTP 方法、`@server`/`@doc`/`@handler`、字符串、struct tag、注释、路径等 |
| 词法与语法解析 | 移植原插件 `Api.flex` / `Api.bnf`，实时报告语法错误 |
| 代码格式化 | 通过 **Reformat Code** 格式化 `.api` 文件：缩进、空格、空行、结构体字段对齐；解析出错时不改动文件。首次使用需在 **Settings › Editor › Code Style › Formatter › Plugin Formatters** 中把 `api` 设为 **Goctl**（OpenIDEA 默认的 Automatic 只优先找语言服务器，没有 `.api` 语言服务器时会提示 "没有可用的语言服务器"） |
| 代码折叠 | 折叠 `type (...)`、结构体、`@server (...)`、`info (...)`、`service { ... }` |
| 注释切换 | 通过语言定义支持 `//` 行注释与 `/* ... */` 块注释 |
| 结构大纲 | Outline / Breadcrumbs 显示类型、字段、service 与路由 |
| Snippets（Live 模板） | `syntax`、`import`、`info`、`type`、`service`、`handler`、`get/post/put/delete/...`、`@doc`/`doc`、`json/xml/path/form` |
| 新建文件模板 | **File › New › File…** 中选择 `Api File`（仅 info 块）或 `Api Template`（完整骨架） |

### 2. 代码智能

- **语义高亮**：类型声明、内建类型、用户结构体引用、路由请求/响应类型、匿名嵌入字段。
- **重复定义检测**：跨 import 的重复类型名、结构体重复字段名、重复 `json` tag。
- **未解析类型检查**：引用未在当前文件及其 import 中声明的类型时报错。
- **导入循环检测**：检测 `.api` 文件之间的循环 import 并报错。
- **Service 名称一致性**：所有 `service` 块必须使用同一个名称。
- **重复 handler / 路由检测**：按 `@server` 的 `group` + handler、`prefix` + method + path 跨文件检测。
- **跳转到声明**：`Ctrl/Cmd+Click` 或 **Go to Declaration** 跳转到类型定义，支持跨 import。
- **查找引用 / 重命名**：通过后台文档索引（`documentIndexers`）在项目内查找类型引用并支持 Rename。
- **补全**：API 关键字、内建类型、当前文件类型名。

### 3. 代码生成（右键 › Generate）

- **Go Code (`goctl api go`)** — 在 `.api` 文件上触发；配置输出目录、`--style`、模板来源（内置 / `--home` / `--remote` + `--branch`）。
- **RPC Code (`goctl rpc protoc`)** — 在 `.proto` 文件上触发；配置 `--go_out`、`--go-grpc_out`、`--zrpc_out`、`--style`、模板来源。
- **Model Code (`goctl model mysql ddl`)** — 在 `.sql` 文件上触发；配置 `--dir`、`--database`（默认取 SQL 文件名）、`--cache` / `--prefix`、`--ignore-columns`（默认 `create_time,update_time`）、`--style`、模板来源。

所有生成器对话框都支持浏览目录（调用 IDE 原生目录选择器）和从 Git 仓库拉取分支列表（`git ls-remote`）。

### 4. Goctl 输出窗口

`goctl` 的 stdout/stderr 实时汇总到 IDE 的 **Output › Goctl** 通道；生成前自动清空并置前显示。
失败时弹出通知，并提供 **Configure Goctl…** 按钮直接打开插件权限/可执行文件设置。
也可以通过 **Tools › Goctl: Show Output** 或命令面板打开输出。

### 5. 设置

**Settings › Tools › Goctl**（API 1.26 的 `group = "tools"`）：

| 配置项 | 说明 |
| --- | --- |
| `style` (`--style`) | 默认命名风格，例如 `gozero`、`goZero`、`go_zero` |
| `templateSource` | `default`（内置）/ `local` / `git` |
| `localTemplateDir` | 本地模板目录（`--home`） |
| `gitRemote` | Git 仓库地址（`--remote`） |
| `gitBranch` | Git 分支（`--branch`） |

> **可执行文件路径**：OpenIDEA 的插件权限模型会把 `process:goctl` 解析并固定到 PATH 上的可执行文件。
> 原插件里的 "goctl 可执行文件路径" 设置项由 **Settings › Plugins › Goctl** 的权限/可执行文件选择替代；
> 绑定到输出中 `[ERROR]` 的 "Configure Goctl…" 通知按钮也会跳转到这里。

## 与原插件的平台差异

- 原插件依赖 JetBrains 的 Color Scheme 页面；OpenIDEA 中 `.api` 的颜色由当前主题统一控制（语法高亮 + 语义 token）。
- "New › New Api File" 对话框改为 OpenIDEA 标准 File Template（`Api File` / `Api Template`），在 **File › New › File…** 中选择，无需额外文件权限。
- 生成器配置对话框是包内 Web 对话框（`[[contributes.dialogs]]`），通过 `postMessage` 与插件代码通信。
- 查找引用（Find Usages）与 Rename 由 `documentIndexers` 提供（仅在可信项目中启用）。

## 权限（Capabilities）

- `project.read`（必需）：读取 import 的 `.api` 文件、解析 project root。
- `process:goctl`（必需）：执行 `goctl`。
- `process:git`（可选）：使用 `git ls-remote` 拉取模板分支列表。

## 开发与构建

要求：Rust（stable，含 `wasm32-wasip2` 目标）。SDK 已内置在 `vendor/openidea-plugin`（OpenIDEA v0.1.64，插件 API 1.27），无需联网拉取 SDK。

```sh
cargo test
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
mkdir -p dist
cp target/wasm32-wasip2/release/goctl_openidea.wasm dist/plugin.wasm
```

> Windows 上如果默认 MinGW 链接器版本过旧（`_Unwind_Resume` 未定义），请设置：
> `set CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=rust-lld`（PowerShell：`$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="rust-lld"`）。

本地联调（需要 `openidea-plugin` CLI）：

```sh
openidea-plugin check
openidea-plugin link
```

在 IDE 的 **Settings › Plugins** 中对插件 **Review Permissions…** 允许后，每次 `cargo build --release --target wasm32-wasip2` 并更新 `dist/plugin.wasm` 后点击 **Reload from disk** 即可。

## GitHub Actions 与发布

`.github/workflows/build.yml` 在 push / PR 时：

1. `cargo test --locked`
2. 构建 `wasm32-wasip2` 组件并复制到 `dist/plugin.wasm`
3. 下载对应 OpenIDEA 版本的 `openidea-plugin` Linux CLI，执行 `openidea-plugin check`
4. `openidea-plugin pack` 打包 `.oiplugin`（若仓库 Secrets 中配置了 `OPENIDEA_SIGNING_KEY` 则使用 `--key` 签名，publisher 取插件 id 前缀）
5. 上传 `oiplugin` 构件

推送形如 `v0.1.0` 的 tag 时，自动创建 GitHub Release 并附加 `.oiplugin` 与 `.sha256`。

### 签名发布（可选）

```sh
openidea-plugin keygen gozero.key   # 生成发布密钥，妥善保管
```

将密钥文件内容放入仓库 Secret `OPENIDEA_SIGNING_KEY`，插件 id 形如 `gozero.goctl` 时即会自动以 `gozero` publisher 签名。
未配置该 Secret 时构建产物为未签名 `.oiplugin`，可通过 **Settings › Plugins › Install Plugin from Package File…** 本地安装。

发布到 OpenIDEA 社区市场（[l0ng-ai/openidea-plugins](https://github.com/l0ng-ai/openidea-plugins)）时，将 Release 中的 `.oiplugin` 地址与 SHA-256 填入对应的 registry 条目即可。

## 相关链接

- [go-zero](https://go-zero.dev/)
- [goctl 文档](https://go-zero.dev/docs/goctl/goctl)
- [原 JetBrains 插件 goctl-intellij](https://github.com/zeromicro/goctl-intellij)
- [OpenIDEA 插件开发文档](https://github.com/l0ng-ai/openidea/tree/main/docs/en/plugins)
