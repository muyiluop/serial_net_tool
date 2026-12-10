#!/usr/bin/env python3
"""把 plugins/*/ 编译、打包成 zip，并生成插件目录 plugins/index.json。

CI 用法：
    python3 tools/ci/package_plugins.py            # 编译 + 打包 + 写 index
    python3 tools/ci/package_plugins.py --no-build # 只打包（本地调试用）

下载地址默认指向 GitHub Release：
    https://github.com/<owner>/<repo>/releases/download/<tag>/<id>-<version>.zip
可用环境变量覆盖：
    GITHUB_SERVER_URL / GITHUB_REPOSITORY / PLUGIN_RELEASE_TAG / PLUGIN_DOWNLOAD_BASE
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import zipfile
from pathlib import Path

FIXED_DATE = (1980, 1, 1, 0, 0, 0)
DEFAULT_BRANCH = "rust"


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def zip_write(zf: zipfile.ZipFile, name: str, data: bytes) -> None:
    info = zipfile.ZipInfo(name, FIXED_DATE)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.external_attr = 0o644 << 16
    zf.writestr(info, data)


def package_plugins(root: Path, target: str, out_dir: Path, build: bool) -> list[dict]:
    plugins_dir = root / "plugins"
    cargo_dir = root / "target" / target / "release"
    out_dir.mkdir(parents=True, exist_ok=True)

    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com").rstrip("/")
    repo = os.environ.get("GITHUB_REPOSITORY", "muyiluop/serial_net_tool")
    tag = os.environ.get("PLUGIN_RELEASE_TAG", "plugins")
    base = os.environ.get(
        "PLUGIN_DOWNLOAD_BASE",
        f"{server}/{repo}/releases/download/{tag}",
    ).rstrip("/")

    entries: list[dict] = []
    for dir in sorted(p for p in plugins_dir.iterdir() if p.is_dir()):
        manifest_path = dir / "manifest.json"
        if not manifest_path.exists():
            continue
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        plugin_id = manifest["id"]
        version = manifest["version"]
        package = manifest.get("package", plugin_id)
        wasm_name = manifest.get("wasm", "plugin.wasm")

        if build:
            print(f"+ cargo build -p {package} --target {target}")
            subprocess.run(
                [
                    "cargo",
                    "build",
                    "--release",
                    "--target",
                    target,
                    "-p",
                    package,
                ],
                cwd=root,
                check=True,
            )

        wasm_path = cargo_dir / f"{package.replace('-', '_')}.wasm"
        if not wasm_path.exists():
            raise SystemExit(f"缺少 wasm 产物：{wasm_path}（先 cargo build --target {target}）")
        wasm = wasm_path.read_bytes()

        packaged = dict(manifest)
        packaged["wasm"] = wasm_name
        packaged["sha256"] = sha256_bytes(wasm)

        zip_path = out_dir / f"{plugin_id}-{version}.zip"
        with zipfile.ZipFile(zip_path, "w") as zf:
            zip_write(zf, "manifest.json", json.dumps(packaged, ensure_ascii=False, indent=2).encode())
            zip_write(zf, wasm_name, wasm)
            icon = dir / "icon.svg"
            if icon.exists():
                zip_write(zf, "icon.svg", icon.read_bytes())
            readme = dir / "README.md"
            if readme.exists():
                zip_write(zf, "README.md", readme.read_bytes())

        data = zip_path.read_bytes()
        entries.append(
            {
                "id": plugin_id,
                "version": version,
                "api": manifest.get("api", 1),
                "name_zh": manifest.get("name_zh", plugin_id),
                "name_en": manifest.get("name_en", plugin_id),
                "description_zh": manifest.get("description_zh", ""),
                "description_en": manifest.get("description_en", ""),
                "download": f"{base}/{zip_path.name}",
                "sha256": sha256_bytes(data),
                "size": len(data),
                "updated": os.environ.get("PLUGIN_UPDATED", ""),
            }
        )
        print(f"  -> {zip_path.name}  {len(data)} B  sha256={sha256_bytes(data)[:12]}…")

    entries.sort(key=lambda item: item["id"])
    return entries


def write_index(root: Path, entries: list[dict]) -> Path:
    index_path = root / "plugins" / "index.json"
    index = {"schema": 1, "api": 1, "plugins": entries}
    index_path.write_text(
        json.dumps(index, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    return index_path


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    parser.add_argument("--target", default="wasm32-wasip1")
    parser.add_argument("--out", type=Path, default=None)
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--branch", default=os.environ.get("GITHUB_REF_NAME", DEFAULT_BRANCH))
    args = parser.parse_args()

    root = args.root.resolve()
    out_dir = args.out or root / "dist-plugins"
    entries = package_plugins(root, args.target, out_dir, not args.no_build)
    index_path = write_index(root, entries)
    print(f"index: {index_path}  ({len(entries)} plugins, branch {args.branch})")
    if not entries:
        print("warning: 没有打包任何插件（plugins/*/manifest.json 缺失？）", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
