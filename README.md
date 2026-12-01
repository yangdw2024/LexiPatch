# 译铸 · LexiPatch

> Rust + Tauri 2 + SQLite 驱动的软件汉化与独立 `.exe` 补丁铸造平台

**译铸 LexiPatch** 面向开发者、开源汉化组与本地化团队，提供从「扫描真实软件目录 → 格式无损解析 → 高并发大模型翻译 → 占位符 QA 校验 → 一键铸造独立 `.exe` 汉化补丁（含 SHA-256 校验与完整备份还原）」的桌面端工作流。

---

## 界面与补丁演示

| 桌面端工作台 | 独立 `.exe` 补丁安装与回滚 |
|---|---|
| ![LexiPatch Workbench](docs/images/workbench.png) | ![LexiPatch Patcher Rollback](docs/images/patcher-rollback.png) |

---

## 核心特性与 10 种格式无损回写

- **10 种外部本地化格式无损回写（Round-Trip Preservation）**：
  支持 `JSON` / `ARB` / `YAML` / `TOML` / `Java .properties` / `INI` / `Gettext .po` / `XML` / `RESX` / `Qt .ts`，在 `tests/roundtrip/` 覆盖注释、键序、缩进、CRLF/LF 换行、UTF-8 BOM、转义符、`{0}`/`%s` 占位符与复数规则（Gettext `msgid_plural`、Android `<plurals>`、Qt `<numerusform>`）回归测试。
- **高并发大模型翻译引擎**：支持 DeepSeek、通义千问、OpenAI、本地 Ollama 及任意 OpenAI 兼容网关（支持 `/v1/models` 模型目录拉取、`reasoning_effort` 思考强度、上下文窗口与最大输出配置、指数退避重试及多模态截图上下文）。
- **占位符 QA 自动校验**：自动检查 `%s`、`%d`、`{0}`、`{{var}}`、`${var}`、HTML/XML 标签与 `\n`/`\t` 转义符是否缺失或多余。
- **独立 `.exe` 汉化安装器（`patcher-stub`）**：
  - 将汉化产物与 SHA-256 清单嵌入纯 Rust Win32 自解压引导器。
  - 安装前执行 **载荷 SHA-256 校验**、**原文件版本/哈希不匹配中止** 与 **多补丁文件冲突检测**。
  - 自动备份原版文件及 SHA-256 至 `.transcore_backup/<patch_id>/`，支持随时一键完整还原。
  - 支持 Qt `.ts` 在打包为 `*.qm` 时自动调用本机 `lrelease.exe` 编译二进制语言包。

---

## 标准汉化操作步骤

1. **配置 AI 模型**：进入「AI 模型配置」，填写 OpenAI 兼容接口的 Base URL 与 API Key（本地保存到系统应用数据目录 `lexipatch.db`，绝不写入仓库），点击「获取可用模型」并测试连通性。
2. **扫描并导入资源**：点击「新建汉化项目」，选择目标软件安装目录或语言包目录，自动扫描可译资源文件；对二进制编译型软件建议先核查是否存在外部语言包。
3. **并发翻译与 QA 审校**：在「翻译工作台」运行 AI 并发翻译（可附加界面截图作上下文），通过「QA 告警」筛选修复占位符偏差，并可用「预览回写文件」核验格式保真结果。
4. **导出独立 `.exe` 补丁并核验**：进入「生成 `.exe` 补丁」导出独立安装器；在目标软件副本目录点击「一键安装汉化」验证界面生效，再测试「还原原版备份」确认原文件字节级还原。

---

## 安全提示与完整性核验（Windows SmartScreen）

由于本开源项目发布的独立 `.exe` 桌面程序与补丁安装包目前**未使用付费 EV 代码签名证书签名**，在 Windows 10/11 上首次下载运行时可能会触发 **Microsoft Defender SmartScreen（“Windows 已保护你的电脑”）** 提示：

1. 点击提示窗口中的 **“更多信息”**，核对应用名称后选择 **“仍要运行”**（仅在从官方 GitHub Releases 下载并核验哈希后执行）。
2. 在 PowerShell 中校验下载文件或生成补丁的 SHA-256 摘要：
   ```powershell
   Get-FileHash .\LexiPatch_2.0.1_x64-setup.exe -Algorithm SHA256
   ```
   将输出的哈希值与 GitHub Releases 页面公布的校验值逐位比对一致后再运行。

---

## 能力边界与真实软件核验说明

- **外部结构化资源型软件（完整闭环已验证）**：如基于 Qt `.ts`/`.qm` 的 **QtGrace**（`src/qt_grace_zh_CN.ts` → `qt_grace_zh_CN.qm`），可通过扫描/提取、大模型翻译、`lrelease` 编译并打入独立 `.exe` 补丁完成界面汉化与完整回滚。
- **纯编译二进制 / 非标准脚本 UI 软件（已知边界，当前不声称支持）**：
  - **VESTA（`VESTA.exe`）**：wxWidgets 编译二进制，目录内 5 个 `.ini` 为数值渲染配置，含 **0 条可译 UI 词条**；LexiPatch 扫描器将其标记为 `empty` 并阻止生成空壳补丁。
  - **VMD（`vmd.exe` + Tcl/Tk 插件）**：主界面为 FLTK C++ 编译二进制，插件为 `.tcl` 脚本；在未引入二进制字符串补丁或 Tcl AST 提取器前，无法通过外部 10 种文本资源格式实现完整汉化。

---

## 快速开始（本地开发与测试）

```powershell
# 1. 安装前端依赖
pnpm install

# 2. 编译独立 .exe 补丁引导器
cargo build --release -p transcore-patcher
Copy-Item target\release\transcore-patcher.exe src-tauri\resources\patcher-stub.exe -Force

# 3. 运行全工作区测试（含 10 格式 Round-Trip 回归套件与补丁安全测试）
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 4. 启动桌面端开发或构建发布包
pnpm tauri dev
pnpm tauri build
```

Python CLI 测试：
```bash
python -m unittest discover -s python/tests -v
```

---

## License

[MIT](LICENSE)
