# Work of other people in this repository

dash itself is under "MIT OR Apache-2.0": see `LICENSE-MIT` and `LICENSE-APACHE`. That does not cover what follows. These parts keep their own licences.

| Where | What | Licence |
|---|---|---|
| `vendor/gpui_platform_windows` | GPUI for Windows 0.3.0 by Zed Industries, changed: `DASH-CHANGES.md` there | Apache-2.0, text in that folder |
| `vendor/gpui_renderer_d3d11` | GPUI's renderer 0.3.0 by Zed Industries, changed: `DASH-CHANGES.md` there | Apache-2.0, text in that folder |
| `vendor/gpui_renderer_d3d11/src/shaders.hlsl`, two marked places | From Slug by Eric Lengyel, and from Windows Terminal by Microsoft | MIT, text below |
| `crates/ui/src/text_input.rs` | Adapted from GPUI's `examples/input.rs`. Copyright Zed Industries, Inc. Changed: see its first lines | **Apache-2.0 only**, text in `LICENSE-APACHE` |
| `scripts/webview2-loader-license.txt` | The licence of Microsoft's WebView2 loader, which is built into `dash.exe` | As in that file |

The libraries that Cargo downloads are not in this repository. `scripts/package.ps1` puts the licences of all that are built into dash into
`THIRD-PARTY-NOTICES.txt` of the download. 13 of them come without a licence text. `scripts/licences` has it from their official source.
uBlock Origin Lite (GPL-3.0) is neither here nor in the download: [docs/UBLOCK.md](docs/UBLOCK.md).

## The MIT licence of the two places in `shaders.hlsl`

Copyright (c) 2017 Eric Lengyel

Copyright (c) Microsoft Corporation. All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
