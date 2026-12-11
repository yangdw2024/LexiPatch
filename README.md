# 译铸 · LexiPatch

[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.24932726.svg)](https://doi.org/10.5281/zenodo.24932726)
[![Release](https://img.shields.io/github/v/release/yangdw2024/LexiPatch?style=flat-square&color=2563eb&label=Release)](https://github.com/yangdw2024/LexiPatch/releases) [![CI](https://img.shields.io/github/actions/workflow/status/yangdw2024/LexiPatch/ci.yml?branch=main&style=flat-square&logo=githubactions&logoColor=white&label=CI)](https://github.com/yangdw2024/LexiPatch/actions/workflows/ci.yml) [![Website](https://img.shields.io/badge/Website-Live_Portal-2563eb?style=flat-square&logo=githubpages&logoColor=white)](https://yangdw2024.github.io/LexiPatch/) [![License](https://img.shields.io/github/license/yangdw2024/LexiPatch?style=flat-square)](LICENSE) [![Platform](https://img.shields.io/badge/platform-Windows-475569?style=flat-square)](https://yangdw2024.github.io/LexiPatch/)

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

- **11+ 种结构化本地化格式无损回写（Round-Trip Preservation）**：
  支持 `JSON` / `ARB` / `YAML` / `TOML` / `Java .properties` / `INI` / `Gettext .po` / `XML` / `RESX` / `Qt .ts` / `HTML`，在 `tests/roundtrip/` 覆盖注释、键序、缩进、CRLF/LF 换行、UTF-8 BOM、转义符、`{0}`/`%s` 占位符与复数规则（Gettext `msgid_plural`、Android `<plurals>`、Qt `<numerusform>`）回归测试。
- **Windows x86 & x64 原生二进制非侵入式运行时汉化（`pe_hook` + `lexipatch-hook`）**：
  - 自动解析 PE32（32 位 x86）与 PE32+（64 位 x64）主程序及同目录 UI / 运行库 DLL 导入表（支持同架构子 DLL 优先识别与非运行库同目录插件 DLL 界面词条提取），识别可代理系统 DLL（`msimg32.dll` / `winmm.dll` / `version.dll`），提取 `.rdata`/`.data` 与 Tcl/Tk 界面词条，并按目标位数打包对应架构的代理 DLL（`lexipatch_hook.dll` / `lexipatch_hook_x86.dll`），支持未译词条实时捕获（`lexipatch_captured.json`）。
  - 通过纯 Rust 编译的通用代理 DLL 启动时挂接 Win32/GDI/UxTheme W/A 系列 IAT 接口（含 `CreateWindowExW/A`、`SetWindowTextW/A`、`SetDlgItemTextA`、`InsertMenuItemW`、`InsertMenuW/A`、`AppendMenuW/A`、`ModifyMenuW/A`、`SendMessageW/A`、`DrawTextW/A`、`TextOutW/A`、`ExtTextOutW`、`GetTextExtentPoint32W/A`、`LoadStringA`、`CreateFontA`、`DrawThemeTextEx` 等；x86 32 位 ANSI 接口内部自动通过 `MultiByteToWideChar` 转 UTF-16 后直调 `*W` 突破系统代码页中文乱码限制），并支持 **Qt4（`QtCore4`/`QtGui4`）、Qt5（`Qt5Core`/`Qt5Widgets`）与 Qt6（`Qt6Core`/`Qt6Gui`/`Qt6Widgets`）** 运行时 C++ 国际化/控件钩子（`QCoreApplication::translate`、`QMetaObject::tr`/`trUtf8`、`QAbstractButton`/`QLabel`/`QGroupBox`/`QAction`/`QMenu`/`QMenuBar`/`QToolBar`/`QTabWidget`/`QMainWindow`/`QWidget::setWindowTitle` 等，兼容 `QIcon` 重载），**零字节修改原 `.exe`**。
- **Windows PE `.rsrc` 静态资源编辑与回滚（`pe_rsrc` + `rsrc_editor`）**：
  - 面向将菜单与模态对话框硬编码在二进制资源段中的 PE32/PE32+ 软件（如 **Gaussian 16W** `g16w.exe`）：自动提取 `RT_MENU`（含 MENU/MENUEX）、`RT_DIALOG`（含 DLGTEMPLATE/DLGTEMPLATEEX）与 `RT_STRING` 字符串表，通过 Win32 `BeginUpdateResourceW`/`UpdateResourceW`/`EndUpdateResourceW` 原地写回重构后的二进制资源，扫描期自动提示 Authenticode 数字签名失效风险，安装器自动备份原 `.exe` 及 SHA-256，支持一键完整还原。
- **纯 Rust Electron `app.asar` 归档解析与重打包（`electron_asar`）**：
  - 内置 Chromium Pickle 头解析与序列化器，自动遍历 `.asar` 内的 `locales/*.json`、`*.properties`、i18n 目录 `.txt` 键值表、`.html` 等界面文本并按单个归档分组合并重打包，精确重算文件偏移与 ASAR v2 `integrity`（SHA-256 整文件及 4 MiB 分块哈希）；自动探测关联 `.exe` 中的 Electron v1/v2+ `EmbeddedAsarIntegrityValidation` Fuse 开关并提示风险。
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
- **Windows 32 位 x86 原生程序与 `.rsrc` 静态资源（已实机验证）**：
  - **Gaussian 16W（`g16w.exe`，Win32 x86 PE32）**：同时支持 `pe_rsrc` 静态二进制写回（顶层 `RT_MENU` 菜单栏/下拉菜单、`RT_DIALOG` 关于弹窗与工具条标签）与 x86 `version.dll` 运行时 `CreateWindowExA->W` 标题栏钩子；`--install` 后主界面/菜单/弹窗均正确渲染中文且无乱码，`--restore` 后 `g16w.exe` SHA-256 逐字节还原。
- **Qt5 / Qt6 运行时钩子（已实机验证）**：
  - **Notepad--（`Notepad--.exe`，MSVC Qt 5.15 x64）**：通过 `winmm.dll` 挂接 `Qt5Core`/`Qt5Widgets`（自动识别 2,184 条词条），UI Automation 验证菜单与控件可正常运行时改写并无残留还原。
  - **Avogadro 2（`avogadro2.exe`，MSVC Qt 6.8 x64 模块化薄壳）**：自动优先识别 `Qt6Core.dll`（绕过 100+ API-set 存根）并补充提取同目录 `AvogadroQtPlugins.dll` 词条（1,431 条）；去除内置 `zh_CN.qm` 恢复纯英文后，通过 `winmm.dll` 挂接 `Qt6Core`/`Qt6Gui`/`Qt6Widgets` 将顶栏 7 组主菜单、工具栏按钮、复选框、停靠面板标题与树形渲染项实时汉化且稳定打开“关于”弹窗。
- **Electron `app.asar` 归档重写（已实机验证）**：
  - **draw.io Desktop（`draw.io.exe`，Electron 44.9.0 + 60 MB `resources/app.asar`）**：自动识别 64 个内嵌可译文本入口并探测 `EmbeddedAsarIntegrityValidation` Fuse（v2 哨兵，关闭状态）；分组重打包 `index.html` 与 `dia.txt` 并重算 ASAR v2 SHA-256 分块哈希后，`draw.io.exe` 实机无报错加载、顶栏“文件”菜单实时生效，`--restore` 后 `app.asar` SHA-256 完全一致。
- **已实机核验的暂不覆盖边界（如实披露）**：
  - **`.NET Single-File WPF` / IL 应用（以 `v2rayN.exe` 为例）**：由 `.NET` / DirectWrite 渲染而非 Win32/Qt IAT 或 ASAR，不属于当前钩子与解包范围（该软件自身已内置完整 `zh-Hans` 资源）。
  - **MinGW/GCC Itanium C++ ABI 的 Qt 程序**：当前 Qt 运行时钩子按 MSVC x64 C++ 符号修饰匹配，MinGW/libstdc++ 导出符号及 32 位 x86 Qt 私有修饰暂不直接生效（推荐优先使用其外部 `.ts`/`.qm` 语言包工作流）。
  - 启用 `EmbeddedAsarIntegrityValidation` Fuse 且经强签名校验的 Electron 应用在重打包 `app.asar` 后需配合解除 Fuse 或重签名，无法仅靠替换 `.asar` 绕过系统级强校验。

---

## 快速开始（本地开发与测试）

```powershell
# 1. 安装前端依赖
pnpm install

# 2. 编译独立 .exe 补丁引导器与 x64 / x86 原生运行时汉化代理 DLL
cargo build --release -p transcore-patcher -p lexipatch-hook
Copy-Item target\release\transcore-patcher.exe src-tauri\resources\patcher-stub.exe -Force
Copy-Item target\release\lexipatch_hook.dll src-tauri\resources\lexipatch_hook.dll -Force

# 如需打包 32 位 x86 目标程序（需先 rustup target add i686-pc-windows-msvc 并配置 x86 MSVC 工具链）：
cargo build --release -p lexipatch-hook --target i686-pc-windows-msvc
Copy-Item target\i686-pc-windows-msvc\release\lexipatch_hook.dll src-tauri\resources\lexipatch_hook_x86.dll -Force

# 3. 运行全工作区测试（含 12 项格式/ASAR Round-Trip 回归套件与补丁安全测试）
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

---

## Governance & Resources

- **Interactive Website**: [https://yangdw2024.github.io/LexiPatch/](https://yangdw2024.github.io/LexiPatch/)
- **Trust & Policies**: [Security Policy](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Changelog](CHANGELOG.md)
