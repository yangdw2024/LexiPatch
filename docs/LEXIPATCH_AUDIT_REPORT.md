# LexiPatch v2.0.1 · G0 只读审计与 G1 工程验证报告

- 审计时间：2026-11-20
- 工作目录：`E:\YDW\Trae_Chinese`
- 基线：本地 `HEAD` = `2f4d1e2`，`origin/main` = `2f4d1e2`（`git rev-list --left-right --count origin/main...HEAD` = `0 0`）
- 方法：只读命令（git / 文件读取 / 公开 GitHub API / raw.githubusercontent）。**本轮未修改任何代码，未构建，未录屏，未发布。**

---

## 一、A01 版本与改动盘点 —— PASS（盘点完成，问题见后）

### 1.1 已跟踪但未提交的修改

| 文件 | 差异 | 影响 |
|---|---|---|
| [README.md](file:///e:/YDW/Trae_Chinese/README.md) | 删除 `pip install lexipatch`，改为源码安装说明 | 修复未同步到远程 |
| [npm/bin/lexipatch.js](file:///e:/YDW/Trae_Chinese/npm/bin/lexipatch.js) | 删除自动 `pip install lexipatch`，改为报错并提示源码构建 | 修复未同步到远程 |
| [src-tauri/tauri.conf.json](file:///e:/YDW/Trae_Chinese/src-tauri/tauri.conf.json#L30) | `"targets": "all"` → `["nsis"]` | 修复未同步到远程 |
| [Cargo.lock](file:///e:/YDW/Trae_Chinese/Cargo.lock) | `transcore-app` 2.0.0 → 2.0.1 | HEAD 锁文件与 manifest 版本不一致 |
| `python/lexipatch/__pycache__/__init__.cpython-313.pyc` | 缓存文件被 Git 跟踪且被修改 | 仓库卫生问题，应移除跟踪 |

### 1.2 未跟踪产物（节选）

`AGENTS.md`、`LEXIPATCH_RELEASE_ACCEPTANCE.md`、`QtGrace_v0.2.7_汉化补丁.exe`、`build/`（含 `VESTA_汉化补丁.exe`、`LexiPatch_演示视频.mp4`、`VESTA_AUDIT_REPORT.html`、大量截图）、`scripts/verify_vesta_patch.py`、`.trae-html-share-packages/`。

### 1.3 版本号一致性

| 位置 | 版本 |
|---|---|
| `package.json` | 2.0.1 |
| `src-tauri/Cargo.toml` | 2.0.1 |
| `src-tauri/tauri.conf.json` | 2.0.1 |
| `npm/package.json` | 2.0.1 |
| `python/pyproject.toml` | 2.0.1 |
| **HEAD 的 `Cargo.lock`** | **2.0.0（不一致）** |

根 `Cargo.toml` 为 workspace 清单，无 `version` 字段，属正常。

### 1.4 远程实际状态（实测，非推测）

- 远程 `README.md` 仍包含 `pip install lexipatch`（raw.githubusercontent 实测）。
- 远程 `src-tauri/tauri.conf.json` 仍为 `"targets": "all"`（实测）。
- 远程 `npm/bin/lexipatch.js` 仍在未安装时自动执行 `pip install --quiet lexipatch`（实测）。
- 标签 `v2.0.0`、`v2.0.1` 已推送；`GET /repos/.../releases` 返回 `[]`，即 **0 个 Release**。
- 唯一一次工作流运行（id 44231017011）`conclusion = failure`。

**结论：三项本地修复均未提交/推送，远程缺陷仍然存在。**

---

## 二、验收矩阵（G0 阶段判定）

| ID | 验收项 | 判定 | 证据 |
|---|---|---|---|
| A01 | 远程/本地版本与改动盘点 | **PASS**（盘点完成） | 上表；`git status`、`git diff`、公开 API |
| A02 | VESTA 可译资源预检 | **FAIL（作为正面样本）** | `D:\VESTA-win64` 共 5 个 INI（`elements.ini` 5820B、`style.ini` 50681B、`VESTA_def.ini` 536B、`VESTA.ini` 1669B、`default.ini` 51802B），`key=value` 行数 **均为 0**；无 JSON/YAML/PO/TS/XML/RESX/properties 文件。只能作"格式支持但 0 词条"的负面样本 |
| A03 | GUI 与 CLI 扫描语义一致 | **FAIL** | Rust：[scanner.rs](file:///e:/YDW/Trae_Chinese/src-tauri/src/scanner.rs#L57-L60) 对 `parse_content` 为空直接 `continue`，故 GUI 返回 0；Python：`scripts/verify_vesta_patch.py:28` 断言 `len(files) == 5`。两套扫描实现不同源，结果不一致且无解释 |
| A04 | 格式保留解析与回写 | **PARTIAL** | [parsers.rs](file:///e:/YDW/Trae_Chinese/src-tauri/src/parsers.rs#L786-L873) 仅 3 个单测（INI 注释、TOML 行内注释、Qt TS 三种 translation 形态）；JSON/YAML/PO/RESX/XML 无测试 |
| A05 | 翻译与占位符 QA | **PARTIAL / 未验证** | `qa.rs` 存在但无单元测试；仅 Python 侧脚本对 2 个正负样例做过断言（`verify_vesta_patch.py:99-104`），GUI 链路未验证 |
| A06 | 非空汉化补丁 | **FAIL** | [packager.rs](file:///e:/YDW/Trae_Chinese/src-tauri/src/packager.rs#L152-L154) 与 [packager.rs](file:///e:/YDW/Trae_Chinese/src-tauri/src/packager.rs#L251-L253) 只检查"文件列表非空"，不检查 `units`/已翻译数，0 词条项目仍可出包。`build\VESTA_汉化补丁.exe`（411,940 B，2026-11-20 15:14）即空补丁实例 |
| A07 | 补丁安装/还原 | **PARTIAL** | `D:\QtGrace_v027_Win7_64bit\bin\qt_grace_zh_CN.qm`（393,750 B）已存在，`.transcore_backup` 下有 `patch_06f3142d9d`、`patch_qtgrace_v027_full` 两个备份；说明曾直接对真实安装目录打补丁。VESTA 目录**无** `.transcore_backup`，即 VESTA 补丁从未安装。无界面生效证据 |
| A08 | 桌面端安装包 | **NOT TESTED** | 本地存在 `target\release\bundle\nsis\译铸 LexiPatch_2.0.1_x64-setup.exe`（3,936,883 B）；未做干净环境安装/启动/卸载验证 |
| A09 | 自动化回归 | **FAIL** | 全仓库仅 3 个 `#[test]`（均位于 `parsers.rs`）；`scanner/packager/qa/db/llm` 无测试；无前端测试；CI 无测试步骤 |
| A10 | 发布流水线预检 | **FAIL** | 工作流 #1 失败于 `Build patcher-stub`（[release.yml](file:///e:/YDW/Trae_Chinese/.github/workflows/release.yml#L32)），`Build Tauri app` 被跳过；`publish-pypi` 成功但 `Publish to PyPI` 被 `env.PYPI_TOKEN != ''` 跳过（[release.yml](file:///e:/YDW/Trae_Chinese/.github/workflows/release.yml#L60-L63)）→ PyPI 无包；远程 `targets: all` 会触发 MSI/WiX；HEAD `Cargo.lock` 版本滞后。失败日志需登录权限，**具体根因未验证** |
| A11 | 参赛视频可信 | **FAIL** | 旧视频/报告以 VESTA 扫描 + QtGrace 词条拼接；"端到端核验"脚本实际用字符串替换伪造译文（`scripts/verify_vesta_patch.py:42-51` 直接把 `// Recent files` 换成中文注释），未经过解析→翻译→QA→回写链路 |
| A12 | 发布与提交 | **BLOCKED** | 等待用户批准，未执行任何 commit/tag/Release |

---

## 三、先前汇报与证据的冲突

| 先前结论 | 实际证据 | 判定 |
|---|---|---|
| "VESTA 端到端核验（全过）" | VESTA 0 词条；补丁为空壳；该目录无备份记录 | 不成立 |
| "README 死链与 npm 断链已修复" | 修复仅存在于工作区，远程 main 未变 | 本地成立、交付不成立 |
| "安装包已构建成功、可交付" | NSIS 包本地存在，但无干净环境安装验证；CI 构建失败；0 Release | 仅"本地构建成功"成立 |
| "QtGrace 3775/3775 已译" | `src\qt_grace_zh_CN.ts`：`<source>` 3775、`<message>` 3781、`type="unfinished"` 0、**非空 `<translation>` 3608** | 数字需修正；且未验证程序是否加载该 .qm |

---

## 四、G1–G4 拟改动范围（本轮不实施，仅报备）

**G1 测试设计**
- 正样本：QtGrace（`D:\QtGrace_v027_Win7_64bit\src\qt_grace_zh_CN.ts`，3775 source）；先复制到工作区副本再操作，禁止直接改安装目录。
- 负样本：VESTA（5 个 INI、0 词条），用于验证"识别但不可译"的提示与空补丁阻断。
- 受控 fixture：INI / JSON / Qt TS 各一份，覆盖保留注释、占位符缺失、0 词条三类边界。

**G2 修复范围**
- `ScannedFileInfo` 增加状态字段（`supported` / `parseable` / `translatable`）与 `ignored_reason`，GUI 展示"识别成功但 0 可译词条"。
- `packager.rs` 增加 `translated == 0` 时拒绝出包的硬校验。
- 统一 Rust scanner 与 Python CLI 的扫描语义（或明示 CLI 为独立实现并加一致性测试）。
- 补 `scanner / packager / qa` 单测与正负用例。

**G3 GUI 实测**：同一目标走完 扫描 → 翻译 → QA → 出包 → 副本安装 → 界面变化 → 还原，逐步留日志与截图。

**G4 发布前置**：提交三项本地修复与锁文件、工作流增加测试步骤与 NSIS 目标、查明 `Build patcher-stub` 失败根因、干净 Windows 环境安装验证。

---

## 五、需要用户批准的动作

1. 是否按 G1 → G2 推进（先建样本与测试，再改 scanner/packager）。
2. 是否允许提交并推送现有三项修复（README、npm bin、tauri targets）与锁文件。
3. 是否允许在修复后重跑 GitHub Actions 并创建 Release（涉及 tag/发布，需单独批准）。

---

## 六、G1 工程修复与测试（2026-11-20）

### 6.1 范围、基线和证据边界

- 分支：`g1-engineering-fixes`；基线 HEAD：`2f4d1e2e3ae80ff78084cf62f4d6cbf187633cdd`。
- 保留并审查了 G0 已有的 `README.md`、npm bin、NSIS target、`Cargo.lock` 修改。
- QtGrace/VESTA 只使用 `build/g1-sandbox/` 隔离副本；未对真实安装目录执行写入、补丁、还原或删除。
- 证据日志保存在未跟踪的 `build/g1-evidence/`，不纳入代码提交。下文 PASS 仅覆盖明确列出的命令和断言。
- 未执行 push、tag、Release、PyPI/npm 发布；G2、真实 GUI 流程和干净环境安装不在本轮已验证范围内。

### 6.2 代码修改清单与 diff 摘要

| 逻辑组 | 文件 | 实际变更 |
|---|---|---|
| 可移植构建 | `.cargo/config.toml`、`.trae/install-node.ps1` | 删除个人 MSVC linker 配置；Node 安装位置改用 `%LOCALAPPDATA%` |
| 扫描契约 | `src-tauri/src/models.rs`、`scanner.rs`、`parsers.rs`、`src/types/index.ts`、`NewProject.tsx` | 增加状态/数量/错误；保留空与非法受支持文件；XML 无根元素判 invalid；前端只默认选择有效词条文件 |
| Python CLI | `python/lexipatch/cli.py`、`python/pyproject.toml` | 对齐扫描状态和多格式提取；声明 YAML/TOML 依赖；文本写入使用 `newline=""` |
| QA 与打包 | `src-tauri/src/qa.rs`、`packager.rs` | 修复正则 panic；占位符正负测试；EXE/ZIP 共用有效变更校验，拒绝空补丁和原文不变补丁 |
| 安装/还原测试 | `patcher-stub/src/main.rs`、`python/tests/test_g1_regression.py` | 在临时目录验证已有文件字节还原、新增文件删除和无关文件不变 |
| 固定输入 | `tests/fixtures/` | 11 个受支持 fixture + 1 个不支持文件，覆盖正常、空、非法、特殊字符、多层目录和翻译状态 |
| 仓库卫生 | `.gitignore`、两个 tracked pyc、`eslint.config.js` | 缓存停止跟踪并防复发；lint 排除生成物/隔离样本/XML fixture，但保留 `src` 检查 |
| 既有发布修复 | `README.md`、`npm/bin/lexipatch.js`、`src-tauri/tauri.conf.json`、`Cargo.lock` | 删除不存在的 PyPI 安装假设；使用 NSIS；锁文件与 app 2.0.1 对齐 |
| 证据文档 | `docs/TASK_PLAN.md`、`docs/FAILURE_LESSONS.md`、本报告 | 记录基线、FL-004 至 FL-017、命令、结果和未验证项 |

### 6.3 修改前后验收矩阵

| ID | 验收项 | G0 | G1 本地结果 | 证据与限制 |
|---|---|---|---|---|
| A01 | 版本与改动一致性 | FAIL | **PASS** | `Cargo.lock` 与 `src-tauri/Cargo.toml` 均为 2.0.1；自动测试和 `cargo metadata --locked` 通过 |
| A02 | 正/负样本预检 | FAIL | **PASS** | 隔离 QtGrace `.ts` = 3775 词条；隔离 VESTA = 5 个 `empty`、0 词条；原始样本哈希见 TASK_PLAN |
| A03 | GUI 后端与 CLI 扫描语义 | FAIL | **PASS（后端契约）** | 两端对 11 个 fixture 的状态/数量逐项断言；**实际 GUI 操作 NOT TESTED** |
| A04 | 格式保留回写 | PARTIAL | **PARTIAL** | INI/TOML/Qt TS 既有格式测试及 Python CRLF 字节测试通过；JSON/YAML/PO/RESX 全量回写保真未逐项验证 |
| A05 | 占位符 QA | PARTIAL | **PASS（库级）** | Rust/Python 覆盖保留、缺失、增加、错误、重复、空目标；**GUI QA 链路 NOT TESTED** |
| A06 | 无有效变更不得出包 | FAIL | **PASS（打包逻辑）** | 空项目、原文不变均报错且不创建 ZIP；真实翻译可出 ZIP；EXE 共用校验但**实际 EXE 出包 NOT TESTED** |
| A07 | 安装/还原数据完整 | PARTIAL | **PASS（隔离函数级）** | Rust patcher 与 Python 临时目录字节断言通过；**真实软件目录、GUI 按钮和界面还原 NOT TESTED** |
| A08 | 桌面安装包 | NOT TESTED | **PARTIAL** | 最终代码生成 app 和 NSIS 包；**干净环境安装/启动/卸载 NOT TESTED** |
| A09 | 自动化回归 | FAIL | **PASS（本地）** | 下表命令实际执行；CI 尚未新增或运行这些测试 |
| A10 | 发布流水线 | FAIL | **PARTIAL** | 本地 release patcher、前端、Tauri/NSIS 构建通过；**GitHub Actions NOT TESTED** |
| A11 | 真实可见汉化闭环 | FAIL | **NOT TESTED** | 本轮未录制新视频，未把 QtGrace 扫描与任何其他项目拼接；旧演示证据仍然无效 |
| A12 | 提交与发布 | BLOCKED | **PASS（仅本地分支提交）/ BLOCKED（远程）** | 仅执行用户批准的本地 commit；push/tag/Release/PyPI/npm 未执行 |
| A13 | 缓存与锁文件卫生 | FAIL | **PASS** | 两个 pyc 停止跟踪，忽略规则及自动测试生效；无二进制缓存新增 |
| A14 | Rust 全局格式检查 | NOT TESTED | **FAIL** | `cargo fmt --all -- --check` 发现包含未修改文件在内的既有格式债务；未用大规模重排掩盖功能 diff |

### 6.4 测试清单、执行命令和真实结果

| 命令 | 结果 | 实际输出/日志 |
|---|---|---|
| `cargo test --workspace --locked` | **PASS** | app 11 passed、2 ignored；patcher 1 passed；其他 target 0 测试。`cargo-test-workspace-final.txt` |
| `cargo test -p transcore-app --lib scanner::tests --locked -- --ignored` | **PASS** | QtGrace/VESTA 2 passed；`cargo-test-real-samples-final.txt` |
| `python -m unittest discover -s python/tests -v` | **PASS** | 6 tests，OK；`python-unittest-final.txt` |
| `pnpm check` | **PASS** | `tsc -b --noEmit` 退出 0；`pnpm-check.txt` |
| `pnpm lint` | **PASS（有警告）** | 退出 0；0 errors、6 个既有 React Hook warnings；`pnpm-lint-final.txt` |
| `pnpm build` | **PASS** | 1652 modules，Vite 构建完成；`pnpm-build.txt` |
| `cargo metadata --locked --no-deps --format-version 1` | **PASS** | 退出 0；`cargo-metadata.json` |
| `cargo build --release -p transcore-patcher --locked` | **PASS** | 重新编译依赖和 patcher，退出 0；`cargo-build-patcher-release.txt` |
| `pnpm tauri build`（临时替换新 patcher，结束后恢复原资源） | **PASS（构建）** | app + 1 个 NSIS bundle；`pnpm-tauri-build-final.txt` |
| `git diff --check` | **PASS** | 退出 0；仅有 LF→CRLF 提示，无 whitespace error |
| `cargo fmt --all -- --check` | **FAIL** | 既有全局格式债务；`cargo-fmt-check.txt`，不得记为通过 |
| GUI 扫描→翻译→QA→出包→安装→可见界面→还原 | **NOT TESTED** | G1 未执行，不以库级测试替代 |
| 实际 EXE 补丁生成、安装和运行 | **NOT TESTED** | 只测试共享打包逻辑和 patcher 函数 |
| 干净 Windows 安装/启动/卸载 | **NOT TESTED** | NSIS 构建成功不等于安装验证 |
| GitHub Actions 新运行 | **NOT TESTED** | 未获 push/tag 授权，远程没有包含本分支的新运行 |

### 6.5 最终构建产物（本地，不是 Release）

| 产物 | 大小 | SHA256 |
|---|---:|---|
| `target/release/transcore-patcher.exe` | 391,680 B | `ACFED9DA1C86AB0409252097DE7325F781E6B42AA36D2AEBDDF4626AD2D57E28` |
| `target/release/transcore-app.exe` | 12,139,008 B | `994CF49AB50580845E41F50E4084651CA068D76575C528EBF785AE7EE6305847` |
| `target/release/bundle/nsis/译铸 LexiPatch_2.0.1_x64-setup.exe` | 3,942,682 B | `54AC0027344060A66110EB6E867C5000DB015B1AE98753CD664752A94E321B45` |

构建后 `src-tauri/resources/patcher-stub.exe` 已恢复为原 SHA256 `C5F105603E35CCA74C40250B54AFB8EBBF35FFD695B67889297CB5EFA01BBFFE`，避免把本地生成的引导器误提交。

### 6.6 绝对路径审查结果

- 已移除个人 MSVC 与 `D:\nodejs` 路径；构建配置自动测试覆盖 Cargo/Workflow/Node 脚本。
- `packager.rs` 仍有 `C:\Qt`、`D:\Qt` 的 `lrelease` 常规安装候选，且先查 PATH；它们不是本次个人 MSVC 编译器硬编码，本轮未改动。
- 未跟踪旧脚本 `scripts/verify_vesta_patch.py` 含 `D:\VESTA-win64`，属于 G0 已判无效的模拟证据，不纳入 G1 提交。
- `build/`、`target/`、旧视频/补丁/截图、`.trae-html-share-packages/` 和其他既有未跟踪材料均不纳入提交。

### 6.7 后续 CI 复验步骤（需要另行批准远程操作）

1. 获批后推送本分支并合并到触发工作流的分支；不要复用旧 run 44231017011 作为新代码证据。
2. 在新的 `windows-latest` 运行中确认 `Build patcher-stub` 不再查找个人 `D:\Microsoft Visual Studio` 路径，并成功生成 `target/release/transcore-patcher.exe`。
3. 在同一新运行记录中核对 `Build Tauri app` 实际执行且产生 NSIS 资产；建议另行运行 `cargo test --workspace --locked`、Python 6 项、`pnpm check`、`pnpm lint`。
4. 记录新的 run ID、commit SHA、日志和资产哈希；只有这些远程证据存在后，A10 才能从 PARTIAL 改为远程 PASS。
5. 干净环境安装、真实 EXE 补丁及可见软件界面验证属于后续验收，不能由 CI 编译成功替代。

### 6.8 未解决风险与阻塞项

- **FAIL**：全局 Rust 格式检查未通过，需独立格式化基线任务。
- **警告**：前端仍有 6 个 Hook dependency warnings；Tauri 提示 identifier 以 `.app` 结尾不推荐，本次未做无关修改。
- **PARTIAL**：并非所有格式的回写保真都逐项测试；远程流水线、安装包实际安装未验证。
- **NOT TESTED**：真实 GUI、实际 EXE 出包/安装、QtGrace 可见界面、干净环境和远程 CI。
- **BLOCKED**：push、tag、Release、PyPI/npm 发布和 G2 都需用户另行批准；G1 交付后停止。
