#!/usr/bin/env node
"use strict";

const { spawnSync } = require("child_process");

function findPython() {
  const candidates = process.platform === "win32" ? ["python", "py"] : ["python3", "python"];
  for (const cmd of candidates) {
    const res = spawnSync(cmd, ["--version"], { stdio: "ignore" });
    if (res.status === 0) return cmd;
  }
  return null;
}

function main() {
  const py = findPython();
  if (!py) {
    console.error("[lexipatch] Python 3 is required. Please install Python 3.9+.");
    process.exit(1);
  }

  const check = spawnSync(py, ["-c", "import lexipatch"], { stdio: "ignore" });
  if (check.status !== 0) {
    console.error(
      "[lexipatch] lexipatch Python engine not found.\n" +
      "  Build it from source:\n" +
      "    pip install --upgrade build\n" +
      "    python -m build python/\n" +
      "    pip install python/dist/*.whl\n" +
      "PyPI package is coming soon."
    );
    process.exit(1);
  }

  const args = ["-m", "lexipatch.cli", ...process.argv.slice(2)];
  const run = spawnSync(py, args, { stdio: "inherit", env: { ...process.env, PYTHONUTF8: "1", PYTHONIOENCODING: "utf-8" } });
  process.exit(run.status === null ? 1 : run.status);
}

main();
