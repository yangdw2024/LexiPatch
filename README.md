# 译铸 · LexiPatch

[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.24932726.svg)](https://doi.org/10.5281/zenodo.24932726)

> Rust + Tauri 2 + SQLite 驱动的软件汉化与独立 `.exe` 补丁铸造平台

**译铸 LexiPatch** 面向开发者、开源汉化组与本地化团队，提供从「扫描真实软件目录 → 格式无损解析 → 高并发大模型翻译 → 占位符 QA 校验 → 一键铸造独立 `.exe` 汉化补丁（含 SHA-256 校验与完整备份还原）」的桌面端工作流。

---

## 界面、补丁与原生软件实机汉化演示

| 桌面端工作台 | 独立 `.exe` 补丁安装与回滚 |
|---|---|
| ![LexiPatch Workbench](docs/images/workbench.png) | ![LexiPatch Patcher Rollback](docs/images/patcher-rollback.png) |

| VESTA（wxWidgets x64 原生程序 · 零字节修改原 exe） | VMD 1.9.3（FLTK + Tcl/Tk x64 原生程序 · 零字节修改原 exe） |
|---|---|
| ![VESTA Localized](docs/images/vesta-localized.png) | ![VMD Localized](docs/images/vmd-localized.png) |

---

## 核心特性

- **10 种外部本地化格式无损回写（Round-Trip Preservation）**：
  支持 `JSON` / `ARB` / `YAML` / `TOML` / `Java .properties` / `INI` / `Gettext .po` / `XML` / `RESX` / `Qt .ts`，在 `tests/roundtrip/` 覆盖注释、键序、缩进、CRLF/LF 换行、UTF-8 BOM、转义符、`{0}`/`%s` 占位符与复数规则（Gettext `msgid_plural`、Android `<plurals>`、Qt `<numerusform>`）回归测试。
- **Windows x64 原生二进制非侵入式运行时汉化（`pe_hook` + `lexipatch-hook`）**：
  - 面向无外部语言包的原生 C++/wxWidgets/FLTK/Qt4/Tk 软件（如 **VESTA**、**VMD**、**GaussView 6**）：自动解析 PE32+ 主程序及同目录 UI 依赖 DLL 导入表，识别可代理系统 DLL（`msimg32.dll` / `winmm.dll` / `version.dll`），静态提取 `.rdata` 与 Tcl/Tk 界面词条，并支持运行时未译词条实时捕获（`lexipatch_captured.json`）。
  - 通过纯 Rust 编译的通用代理 DLL 启动时即挂接主程序与同目录子 DLL 的 Win32/GDI/UxTheme IAT（`CreateWindowExW`、`SetWindowTextW`、`InsertMenuItemW`、`AppendMenuW`、`SendMessageW`、`DrawTextW`、`TextOutW`、`ExtTextOutW`、`GetTextExtentPoint32W`、`DrawThemeTextEx` 等）与 Qt4 运行时国际化/控件接口（`QCoreApplication::translate`、`QMetaObject::tr`/`trUtf8`、`QAbstractButton`/`QLabel`/`QAction`/`QMenu`/`QTabWidget` 等），**零字节修改原 `.exe`**，删除代理 DLL 与 `lexipatch_l10n.json` 即可 100% 瞬间还原。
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

## 真实软件核验与能力边界

- **外部结构化资源型软件（已实机验证）**：如基于 Qt `.ts`/`.qm` 的 **QtGrace**（`src/qt_grace_zh_CN.ts` → `qt_grace_zh_CN.qm`），可通过扫描/提取、大模型翻译、`lrelease` 编译并打入独立 `.exe` 补丁完成界面汉化与完整回滚。
- **Windows x64 原生编译二进制软件（非侵入式 `pe_hook` 已实机验证）**：
  - **VESTA（`VESTA.exe`，wxWidgets x64）**：通过代理 `msimg32.dll` + Win32/GDI/UxTheme IAT Hook 实现菜单栏、工具栏、左侧面板、按钮及底部页签完整中文渲染；原 `VESTA.exe` 零字节修改，卸载补丁即可 100% 瞬间回滚。
  - **VMD 1.9.3（`vmd.exe`，FLTK + Tcl/Tk x64）**：通过代理 `winmm.dll` + Win32/GDI IAT Hook（含 `TextOutW`/`GetTextExtentPoint32W`/`CreateFontA` CJK 字体链接修复）与 `.tcl` 插件菜单提取实现 `VMD 主窗口`、`图形表示` 及部分 Tcl 扩展菜单中文渲染；原 `vmd.exe` 零字节修改，卸载补丁即可 100% 瞬间回滚。
  - **GaussView 6（`gview.exe`，Qt 4.8 x64 模块化 DLL 架构）**：主 `.exe` 不直接导入 `WINMM.dll`，由同目录 `QtGui4.dll` 间接导入。经扩展同目录子 DLL IAT 扫描、启动期子模块 IAT 挂接及 Qt4 `QCoreApplication::translate` / `QMetaObject::tr`/`trUtf8` + 常用 `QtGui4` 控件设置器 Hook 后，实机沙盒验证主菜单栏、下拉菜单、工具栏构建器标签、视图状态栏、`GaussView 提示` 对话框按钮与 `Gaussian 计算设置` 主面板/底部按钮已可稳定中文渲染且零崩溃（仅部分未挂接的 `QComboBox::addItem` 下拉项及外置 `.html` 帮助文档保持原文）。
- **已实机核验的不适用架构边界（如实披露）**：
  - **`.NET Single-File WPF` 应用（以 `v2rayN.exe` 为例）**：程序由 `.CLR_UEF` 单文件捆绑并通过 `wpfgfx_cor3.dll` / DirectWrite 渲染，主导入表无 `msimg32`/`winmm`/`version` 与 GDI 文本 API，不属于 Win32 IAT 代理适用范围（且该软件自身已内置完整 `zh-Hans` 官方资源）。
  - **`32 位 x86 PE32` 原生应用（以 `Gaussian 16W` `g16w.exe` 为例）**：界面文本主要位于 `.rsrc` 模态对话框资源并采用 ANSI Win32 调用；当前 `lexipatch-hook` 仅构建 `x86_64`（PE32+）代理 DLL，暂不覆盖 32 位进程与 `.rsrc` 二进制资源重写。
  - 其余 Electron / CEF / Chromium 网页渲染器或纯自定义位图字体的软件亦不在当前 Win32 IAT 代理覆盖范围内。

---

## 快速开始（本地开发与测试）

```powershell
# 1. 安装前端依赖
pnpm install

# 2. 编译独立 .exe 补丁引导器与原生运行时汉化代理 DLL
cargo build --release -p transcore-patcher -p lexipatch-hook
Copy-Item target\release\transcore-patcher.exe src-tauri\resources\patcher-stub.exe -Force
Copy-Item target\release\lexipatch_hook.dll src-tauri\resources\lexipatch_hook.dll -Force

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
