# G1 工程修复与测试计划

## 目标与不可接受结果

目标：在独立分支上用可复现测试证明并修复已确认的 CI、扫描语义、QA、空补丁和仓库卫生缺陷。不可接受：把测试数量当可靠性、把 PARTIAL/NOT TESTED 写成 PASS、直接修改真实安装目录、推送或发布。

## 基线（2026-11-20）

- 分支：`g1-engineering-fixes`；HEAD：`2f4d1e2e3ae80ff78084cf62f4d6cbf187633cdd`。
- 保留的未提交修复：`README.md`、`npm/bin/lexipatch.js`、`src-tauri/tauri.conf.json`、`Cargo.lock`。
- Git 跟踪的生成文件：`python/lexipatch/__pycache__/__init__.cpython-313.pyc`、`python/lexipatch/__pycache__/cli.cpython-313.pyc`、`src-tauri/resources/patcher-stub.exe`。
- 可执行文件：`src-tauri/resources/patcher-stub.exe` 与 `target/release/transcore-patcher.exe` SHA256 均为 `C5F105603E35CCA74C40250B54AFB8EBBF35FFD695B67889297CB5EFA01BBFFE`；`target/release/transcore-app.exe` 为 `6D2CDEBFAA45E33E23E55EFFA61EF493818C69C578D359DD6CE626AE56D9216C`。

## 样本预检与隔离

- QtGrace 正样本只使用 `build/g1-sandbox/QtGrace_v027_Win7_64bit`；原始 `src/qt_grace_zh_CN.ts` 与副本 SHA256 均为 `B0987C4B77069CCFEB739041A53A9706223B4BA8242350FA310C455C41772A98`。
- VESTA 负样本只使用 `build/g1-sandbox/VESTA-win64`；5 个 INI 的原件与副本哈希一致，预检可译词条为 0。
- 小型固定 fixture 放在 `tests/fixtures/`，覆盖正常、空词条、非法/不支持、占位符、多层目录、已译/未译状态。
- 禁止对 `D:\VESTA-win64`、`D:\QtGrace_v027_Win7_64bit` 执行写入、补丁、还原或删除。

## 拟变更文件

- `.cargo/config.toml`：移除个人机器 MSVC linker 绝对路径。
- `src-tauri/src/scanner.rs`、`models.rs`、必要的前端扫描视图、`python/lexipatch/cli.py`：统一受支持文件、0 词条状态与可译数量语义。
- `src-tauri/src/packager.rs`：没有任何实际内容变更时拒绝出包。
- `src-tauri/src/qa.rs` 与 Python QA：按测试证据做最小修复。
- `tests/fixtures/`、`python/tests/`、Rust 单元测试：先复现失败，再验证修复。
- `.gitignore` 与已跟踪 `__pycache__`：防止缓存再次进入版本控制。
- `docs/LEXIPATCH_AUDIT_REPORT.md`、`docs/FAILURE_LESSONS.md`：记录前后矩阵、FL-004 及新增失败。

## 验证顺序与批准点

1. 新测试在旧逻辑下失败并保存命令/输出。
2. 最小修复后执行 Rust、Python、前端检查和必要本地构建。
3. 审查完整 diff、敏感信息、生成文件和验收矩阵。
4. 仅在本分支按逻辑拆分 commit；完成 G1 后停止。push/tag/Release/PyPI/npm 均未获批准。
