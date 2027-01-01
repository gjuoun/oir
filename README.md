# oir

A small, fast coding-agent runtime in Rust.

**Docs, install, everything → https://oir.qqntt.com**

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

macOS 13.0 (Ventura) or newer is required for the macOS binary (it links the system libsqlite3, SQLite >= 3.38); other platforms use the bundled SQLite.

Release assets: `oir-linux-x64` / `oir-darwin-arm64` / `oir-windows-x64.exe` are the plain binaries. The `oir-ui-linux-x64` / `oir-ui-darwin-arm64` / `oir-ui-windows-x64.exe` assets are built with `--features ui` and embed the web panel (`oir ui` opens it; size is not gated for the ui legs this release). `install.sh` installs the plain binary; download an `oir-ui-*` asset from the Release directly if you want the panel.

[MITNC-1.0](LICENSE)
