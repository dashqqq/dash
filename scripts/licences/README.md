# Licence texts that are missing in the packages of crates.io

Copied without a change from the official source of each library, at the commit that its package names (`.cargo_vcs_info.json`), on 27 December 2026.
`package.ps1` puts them into `THIRD-PARTY-NOTICES.txt`. A folder belongs to one version: after an upgrade, look again.

| Folder | Source | Commit |
|---|---|---|
| `accesskit-0.24.1` | github.com/AccessKit/accesskit | `a55d3e1a18bb9ef0e4bccc9083fb13c3e0ad8969` |
| `accesskit_consumer-0.38.0`, `accesskit_windows-0.34.0` | github.com/AccessKit/accesskit | `c88605b96d04431f9c3c792464a0f2f253480e94` |
| `lyon_geom-1.0.20` | github.com/nical/lyon | `db98d26a1a90076a7a894262dcb51117eef643c8` |
| `lyon_path-1.0.19` | github.com/nical/lyon | `56219c95c658d4f39de7b190d98e57d5773ba241` |
| `profiling-1.0.18`, `profiling-procmacros-1.0.18` | github.com/aclysma/profiling | `8271551172eb6fa4cba47369aedd93790c623df9` |
| `svg_fmt-0.4.5` | github.com/nical/rust_debug | `93f414cd572b5c2781df93dbdc068ed13443d05a` |
| `taffy-0.16.1` | github.com/DioxusLabs/taffy | `d0ab9cf7344d702d2d24774d31e5237bde989c14` |
| `webview2-com-0.39.1`, `webview2-com-sys-0.39.1` | github.com/wravery/webview2-rs | `edc2caf886175ccaebe86078c9cfe1ae2a187328` |
| `webview2-com-macros-0.8.1` | github.com/wravery/webview2-rs | `dffa41a8a46d3f5565eefbff2de57d38d399f158` |
| `seahash-4.1.0` | gitlab.redox-os.org/redox-os/seahash | `3088c5c912b70b586d27bf553fbe964e025a2c89`, see below |
| `gpui-shaders`, `slug-LICENSE-MIT` | github.com/EricLengyel/Slug | `be3c13eb7d63f9e8aa5c583e42d92c374cb91d98`, the one that the shader names |
| `gpui-shaders`, `terminal-LICENSE` | github.com/microsoft/terminal | `1283c0f5b99a2961673249fa77c6b986efb5086c`, the one that the shader names |

**SeaHash 4.1.0** says "MIT" in its `Cargo.toml` and had no text (commit `94b632ae`). The text here is from the very next commit of its owners, "add missing MIT license text".

The authors of AccessKit are in its file `AUTHORS`, because its MIT text names nobody.
