# Flatpak

- `io.github.chethankailash.Mimamori.Devel.json` is a **development and CI** manifest. It builds from the local checkout and allows
  network access during the build so cargo can fetch crates.

  ```sh
  flatpak install --user flathub org.gnome.Sdk//50 org.gnome.Platform//50 org.freedesktop.Sdk.Extension.rust-stable//25.08
  flatpak-builder --user --install --force-clean build-dir build-aux/flatpak/io.github.chethankailash.Mimamori.Devel.json
  flatpak run io.github.chethankailash.Mimamori
  ```

- **For Flathub submission (SRS PKG-001)**, Flathub requires offline builds. Before submitting:
  1. Generate `cargo-sources.json` from `Cargo.lock` with `flatpak-cargo-generator.py` (from `flatpak/flatpak-builder-tools`).
  2. Create the Flathub manifest. Use a `git` source pinned to a release tag plus `cargo-sources.json`, set
     `CARGO_NET_OFFLINE=true`, use `cargo --offline build`, and **remove** `--share=network` from `build-args`.
  3. Run `flatpak-builder-lint manifest` and `flatpak-builder-lint repo`.
  4. Explain the `--talk-name=org.freedesktop.Flatpak` permission in the submission PR (see below).

- Check the runtime version and the matching rust-stable extension branch each GNOME cycle.

## Permission rationale (SRS NFR-015)

| Permission | Why |
|---|---|
| `--talk-name=org.freedesktop.Flatpak` | Starts `mimamori-collector` on the host via `flatpak-spawn --host`. The sandbox has its own PID namespace and cannot see host processes (`docs/architecture.md`). |
| `--device=dri` | GPU-accelerated rendering. |
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | Standard display access. |
| *(no network)* | Mimamori never uses the network (SRS NFR-020). The Devel manifest's build-time network access is for cargo only and is removed for Flathub. |
