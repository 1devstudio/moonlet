//! The render check and snapshots of a design system's cards (X64, ADR
//! 0013). The moonlet app renders each card in its sandboxed canvas and
//! judges it with design-sync's rubric; this module keeps what it found in
//! the system's `.cache/`: `render-check.json`, and the screenshots.

use std::path::PathBuf;

use anyhow::{Result, bail};
use moonlet_proto::methods::RenderMetrics;
use serde::{Deserialize, Serialize};

use super::store::Store;
use super::{card, check, fsx};

/// What `--render` and `snap` say when no moonlet app is there to render.
pub const NO_APP: &str = "Open moonlet to render cards";

/// A screenshot this size or more is never `blank`; one smaller is looked at.
pub const BLANK_BELOW: usize = 5 * 1024;

/// The widest or tallest screenshot decoded; a real card's is far smaller.
const MAX_SIDE: u32 = 16384;

/// The most pixels a decoded screenshot may have; a real card's has far fewer.
const MAX_PIXELS: u64 = 8192 * 8192;

/// Whether a card's screenshot is `blank`. Under `BLANK_BELOW` it is
/// decoded, and blank when every pixel equals the first: the daemon does not
/// know the page's background (a card may set its own), so the first pixel
/// stands for it. A PNG of `BLANK_BELOW` or more is not blank and is not
/// decoded. A PNG that fails to decode, or whose header is over the caps, is
/// blank.
pub fn is_blank(bytes: &[u8]) -> bool {
    if bytes.len() >= BLANK_BELOW {
        return false;
    }
    let limits = png::Limits { bytes: 16 * 1024 * 1024 };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = match decoder.read_info() {
        Ok(reader) => reader,
        Err(_) => return true,
    };
    let (width, height) = (reader.info().width, reader.info().height);
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return true;
    }
    // Expanded, a pixel is whole bytes: its samples at 8 or 16 bits each.
    let (color, depth) = reader.output_color_type();
    let pixel = color.samples() * (depth as usize).div_ceil(8);
    // Interlaced rows come pass by pass, and the first pass starts at (0,0).
    let mut first: Option<Vec<u8>> = None;
    loop {
        let row = match reader.next_row() {
            Ok(Some(row)) => row,
            Ok(None) => return true,
            Err(_) => return true,
        };
        let mut pixels = row.data().chunks_exact(pixel);
        if first.is_none() {
            first = pixels.next().map(<[u8]>::to_vec);
        }
        let Some(first) = &first else { continue };
        if !pixels.all(|p| p == first.as_slice()) {
            return false;
        }
    }
}

/// Where the render check's results go, in the system's folder.
pub const REPORT: &str = ".cache/render-check.json";

/// One card as the app rendered it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderResult {
    /// Relative to the design system's folder.
    pub path: String,
    /// The rubric's flags it raised (`rootEmpty`, `errs`, …, `thin`, `bad`).
    pub flags: Vec<String>,
    /// Its page errors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    /// Why it could not be rendered; such a card is `bad`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl RenderResult {
    /// The card at `path` as the app judged it, or, when the app could not
    /// render it, `bad` with why.
    pub fn new(path: String, answer: Result<RenderMetrics, String>) -> Self {
        match answer {
            Ok(m) => RenderResult {
                path,
                flags: m.flags,
                errors: m.errors,
                error: None,
            },
            Err(why) => RenderResult {
                path,
                flags: vec!["bad".into()],
                errors: Vec::new(),
                error: Some(why),
            },
        }
    }
}

/// The counts `design check --render` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderCounts {
    pub total: usize,
    pub bad: usize,
    pub thin: usize,
    pub variants_identical: usize,
}

/// A card the render check loads: its path in the system and its viewport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderJob {
    pub path: String,
    pub viewport: (u32, u32),
}

/// A card to snap: its path in the system, the viewport, and the snippet
/// shown alone, by its full id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapTarget {
    pub path: String,
    pub viewport: (u32, u32),
    pub variant: Option<String>,
}

#[derive(Serialize)]
struct Report<'a> {
    #[serde(flatten)]
    counts: RenderCounts,
    cards: &'a [RenderResult],
}

/// The counts of `cards`.
pub fn counts(cards: &[RenderResult]) -> RenderCounts {
    let has = |c: &RenderResult, f: &str| c.flags.iter().any(|x| x == f);
    RenderCounts {
        total: cards.len(),
        bad: cards.iter().filter(|c| has(c, "bad")).count(),
        thin: cards.iter().filter(|c| has(c, "thin")).count(),
        variants_identical: cards.iter().filter(|c| has(c, "variantsIdentical")).count(),
    }
}

/// Where the screenshot goes in `.cache/screenshots/`: the card's own path,
/// so two cards with one file name in two groups never share it, as
/// `<card path without .html>[--<variant>]-<w>x<h>.png`, such as
/// `components/custom/row/row--ghost-720x200.png`.
pub fn screenshot_path(target: &SnapTarget) -> String {
    let card = target.path.trim_end_matches(".html");
    let variant = target
        .variant
        .as_deref()
        .map(|v| format!("--{}", v.rsplit('/').next().unwrap_or(v)))
        .unwrap_or_default();
    let (w, h) = target.viewport;
    format!("{card}{variant}-{w}x{h}.png")
}

/// A card's path in a system: `components/<group>/<name>/<name>.html`,
/// `foundations/<name>/<name>.html` or `ui_kits/<kit>/<screen>.html`, with
/// no empty, `.` or `..` part, and not a proposal.
fn is_card_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let shape = match parts.first() {
        Some(&"components") => parts.len() == 4,
        Some(&"foundations" | &"ui_kits") => parts.len() == 3,
        _ => false,
    };
    shape
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains('\\'))
        && path.ends_with(".html")
        && !path.ends_with(".proposed.html")
}

impl Store {
    /// The cards the render check loads: every card of the system, a
    /// proposal waiting to be settled left out, with the viewport its
    /// marker names (900×700 without one).
    pub fn render_cards(&self, workspace: &str, slug: &str) -> Result<Vec<RenderJob>> {
        let dir = self.system_dir(workspace, slug)?;
        let mut out = Vec::new();
        for file in check::html_files(&dir) {
            let path = check::rel(&dir, &file);
            if !is_card_path(&path) {
                continue;
            }
            let text = fsx::read_inside(&dir, &file)?;
            let viewport = card::parse_marker(&text).map_or(card::DEFAULT_VIEWPORT, |m| m.viewport);
            out.push(RenderJob { path, viewport });
        }
        Ok(out)
    }

    /// The card `path` of the system to snap, at `viewport` (else its
    /// marker's), showing only the snippet `variant` names: its full id, or
    /// the last part of it.
    pub fn snap_target(
        &self,
        workspace: &str,
        slug: &str,
        path: &str,
        variant: Option<&str>,
        viewport: Option<(u32, u32)>,
    ) -> Result<SnapTarget> {
        let dir = self.system_dir(workspace, slug)?;
        if !is_card_path(path) {
            bail!("{path} is not a card of {slug}");
        }
        // Through a handle opened from the system's folder: never a file
        // a link points to outside it.
        let text = fsx::read_inside(&dir, &dir.join(path))?;
        let variant = match variant {
            None => None,
            Some(v) => {
                let snippets = card::snippets(&text);
                let found = snippets
                    .iter()
                    .find(|s| s.as_str() == v || s.rsplit('/').next() == Some(v));
                match found {
                    Some(s) => Some(s.clone()),
                    None => bail!("{path} has no variant \"{v}\""),
                }
            }
        };
        let viewport = viewport.unwrap_or_else(|| {
            card::parse_marker(&text).map_or(card::DEFAULT_VIEWPORT, |m| m.viewport)
        });
        Ok(SnapTarget {
            path: path.to_string(),
            viewport,
            variant,
        })
    }

    /// Writes `.cache/render-check.json`: the counts, then each card with
    /// the flags it raised. Returns the counts.
    pub fn write_render_check(
        &self,
        workspace: &str,
        slug: &str,
        cards: &[RenderResult],
    ) -> Result<RenderCounts> {
        let dir = self.system_dir(workspace, slug)?;
        let counts = counts(cards);
        let mut json = serde_json::to_string_pretty(&Report { counts, cards })?;
        json.push('\n');
        fsx::write_inside(&dir, &dir.join(REPORT), json.as_bytes())?;
        Ok(counts)
    }

    /// Saves a card's screenshot in `.cache/screenshots/` and returns its path.
    pub fn write_screenshot(
        &self,
        workspace: &str,
        slug: &str,
        target: &SnapTarget,
        png: &[u8],
    ) -> Result<PathBuf> {
        let dir = self.system_dir(workspace, slug)?;
        let path = dir.join(".cache/screenshots").join(screenshot_path(target));
        fsx::write_inside(&dir, &path, png)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::store::Cover;

    fn put(dir: &std::path::Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
    }

    fn card(path: &str, flags: &[&str]) -> RenderResult {
        RenderResult {
            path: path.into(),
            flags: flags.iter().map(|f| f.to_string()).collect(),
            errors: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn the_render_check_writes_each_cards_flags_and_the_counts() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::new(home.path());
        let slug = store
            .create_system("w1", "storefront", vec![], Cover::Core, 1)
            .unwrap();
        let mut field = card("components/forms/field/field.html", &["errs", "bad"]);
        field.errors = vec!["link did not load: ../../../missing.css".into()];
        let mut menu = card("components/menus/menu/menu.html", &["bad"]);
        menu.error = Some("the card did not finish loading in 15 s".into());
        let cards = vec![
            card("components/buttons/button/button.html", &[]),
            field,
            menu,
            card(
                "components/forms/select/select.html",
                &["nameOnly", "variantsIdentical", "thin"],
            ),
        ];
        assert_eq!(
            store.write_render_check("w1", &slug, &cards).unwrap(),
            RenderCounts {
                total: 4,
                bad: 2,
                thin: 1,
                variants_identical: 1
            }
        );
        assert_eq!(
            std::fs::read_to_string(
                home.path()
                    .join("design/library/systems/storefront/.cache/render-check.json")
            )
            .unwrap(),
            r#"{
  "total": 4,
  "bad": 2,
  "thin": 1,
  "variants_identical": 1,
  "cards": [
    {
      "path": "components/buttons/button/button.html",
      "flags": []
    },
    {
      "path": "components/forms/field/field.html",
      "flags": [
        "errs",
        "bad"
      ],
      "errors": [
        "link did not load: ../../../missing.css"
      ]
    },
    {
      "path": "components/menus/menu/menu.html",
      "flags": [
        "bad"
      ],
      "error": "the card did not finish loading in 15 s"
    },
    {
      "path": "components/forms/select/select.html",
      "flags": [
        "nameOnly",
        "variantsIdentical",
        "thin"
      ]
    }
  ]
}
"#
        );
    }

    const BUTTON: &str = "<!-- @dsCard group=\"Buttons\" name=\"Button\" viewport=\"320x140\" -->\n<!doctype html>\n<html><body><section class=\"ds-cell\" data-snippet=\"buttons/button/primary\"><h4>primary</h4><div class=\"ds-mount\"><button class=\"btn\">Run</button></div></section>\n<section class=\"ds-cell\" data-snippet=\"buttons/button/ghost\"><h4>ghost</h4><div class=\"ds-mount\"><button class=\"btn btn--ghost\">Cancel</button></div></section></body></html>\n";

    #[test]
    fn a_snapshot_is_saved_under_the_cards_name_its_variant_and_viewport() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::new(home.path());
        let slug = store
            .create_system("w1", "storefront", vec![], Cover::Core, 1)
            .unwrap();
        let dir = home.path().join("design/library/systems/storefront");
        put(&dir, &[("components/buttons/button/button.html", BUTTON)]);
        let card = "components/buttons/button/button.html";
        // The marker's viewport, the whole card.
        let whole = store.snap_target("w1", &slug, card, None, None).unwrap();
        assert_eq!(
            whole,
            SnapTarget {
                path: card.into(),
                viewport: (320, 140),
                variant: None
            }
        );
        let png = b"\x89PNG\r\n\x1a\n fake";
        assert_eq!(
            store.write_screenshot("w1", &slug, &whole, png).unwrap(),
            dir.join(".cache/screenshots/components/buttons/button/button-320x140.png")
        );
        assert_eq!(
            std::fs::read(
                dir.join(".cache/screenshots/components/buttons/button/button-320x140.png")
            )
            .unwrap(),
            png
        );
        // A variant by the last part of its id, at another viewport.
        let ghost = store
            .snap_target("w1", &slug, card, Some("ghost"), Some((600, 400)))
            .unwrap();
        assert_eq!(ghost.variant.as_deref(), Some("buttons/button/ghost"));
        assert_eq!(
            store.write_screenshot("w1", &slug, &ghost, png).unwrap(),
            dir.join(".cache/screenshots/components/buttons/button/button--ghost-600x400.png")
        );
    }

    #[test]
    fn a_snapshot_names_a_card_of_the_system_and_one_of_its_variants() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let store = Store::new(home.path());
        let slug = store
            .create_system("w1", "storefront", vec![], Cover::Core, 1)
            .unwrap();
        let dir = home.path().join("design/library/systems/storefront");
        put(
            &dir,
            &[
                ("components/buttons/button/button.html", BUTTON),
                ("components/buttons/button/button.proposed.html", BUTTON),
                ("README.md", "# storefront\n"),
            ],
        );
        put(outside.path(), &[("card.html", BUTTON)]);
        std::fs::create_dir_all(dir.join("components/menus/menu")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("card.html"),
            dir.join("components/menus/menu/menu.html"),
        )
        .unwrap();
        for bad in [
            "components/buttons/button/button.proposed.html",
            "components/buttons/../buttons/button/button.html",
            "/components/buttons/button/button.html",
            "README.md",
            "components/menus/menu/menu.html",
            "components/forms/field/field.html",
        ] {
            assert!(
                store.snap_target("w1", &slug, bad, None, None).is_err(),
                "{bad}"
            );
        }
        let err = store
            .snap_target(
                "w1",
                &slug,
                "components/buttons/button/button.html",
                Some("danger"),
                None,
            )
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "components/buttons/button/button.html has no variant \"danger\""
        );
    }

    #[test]
    fn the_render_check_loads_every_card_at_its_viewport_but_proposals() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::new(home.path());
        let slug = store
            .create_system("w1", "storefront", vec![], Cover::Core, 1)
            .unwrap();
        let dir = home.path().join("design/library/systems/storefront");
        put(
            &dir,
            &[
                ("components/buttons/button/button.html", BUTTON),
                ("components/buttons/button/button.proposed.html", BUTTON),
                (
                    "ui_kits/app/main.html",
                    "<!-- @dsCard group=\"Layouts\" name=\"Main\" viewport=\"1440x900\" -->\n<p>Main</p>\n",
                ),
                ("foundations/colours/colours.html", "<p>no marker</p>\n"),
                ("guidelines/page.html", "<p>a guideline</p>\n"),
            ],
        );
        assert_eq!(
            store.render_cards("w1", &slug).unwrap(),
            vec![
                RenderJob {
                    path: "components/buttons/button/button.html".into(),
                    viewport: (320, 140)
                },
                RenderJob {
                    path: "foundations/colours/colours.html".into(),
                    viewport: card::DEFAULT_VIEWPORT
                },
                RenderJob {
                    path: "ui_kits/app/main.html".into(),
                    viewport: (1440, 900)
                },
            ]
        );
    }

    #[test]
    fn render_results_and_screenshots_never_follow_a_link_the_agent_left() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let store = Store::new(home.path());
        let slug = store
            .create_system("w1", "storefront", vec![], Cover::Core, 1)
            .unwrap();
        let dir = home.path().join("design/library/systems/storefront");
        put(&dir, &[("components/buttons/button/button.html", BUTTON)]);
        std::os::unix::fs::symlink(outside.path(), dir.join(".cache")).unwrap();
        let target = store
            .snap_target(
                "w1",
                &slug,
                "components/buttons/button/button.html",
                None,
                None,
            )
            .unwrap();
        let _ = store.write_render_check("w1", &slug, &[]);
        let _ = store.write_screenshot("w1", &slug, &target, b"png");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_card_the_app_could_not_render_is_bad_with_why() {
        let path = "components/menus/menu/menu.html".to_string();
        assert_eq!(
            RenderResult::new(
                path.clone(),
                Err("the card did not finish loading in 15 s".into())
            ),
            RenderResult {
                path: path.clone(),
                flags: vec!["bad".into()],
                errors: vec![],
                error: Some("the card did not finish loading in 15 s".into()),
            }
        );
        let measured = moonlet_proto::methods::RenderMetrics {
            flags: vec!["errs".into(), "bad".into()],
            errors: vec!["img did not load: hero.png".into()],
        };
        assert_eq!(
            RenderResult::new(path.clone(), Ok(measured)),
            RenderResult {
                path,
                flags: vec!["errs".into(), "bad".into()],
                errors: vec!["img did not load: hero.png".into()],
                error: None,
            }
        );
    }

    #[test]
    fn two_cards_with_one_file_name_in_two_groups_keep_their_own_screenshots() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::new(home.path());
        let slug = store
            .create_system("w1", "storefront", vec![], Cover::Core, 1)
            .unwrap();
        let dir = home.path().join("design/library/systems/storefront");
        let row = |group: &str| {
            format!(
                "<!-- @dsCard group=\"{group}\" name=\"Row\" -->\n<section class=\"ds-cell\" data-snippet=\"{group}/row/default\"><div class=\"ds-mount\">Row</div></section>\n"
            )
        };
        put(
            &dir,
            &[
                ("components/forms/row/row.html", &row("forms")),
                ("components/custom/row/row.html", &row("custom")),
                ("ui_kits/app/row.html", &row("layouts")),
            ],
        );
        let mut saved = Vec::new();
        for (card, png) in [
            ("components/forms/row/row.html", b"forms".as_slice()),
            ("components/custom/row/row.html", b"custom".as_slice()),
            ("ui_kits/app/row.html", b"layout".as_slice()),
        ] {
            let target = store.snap_target("w1", &slug, card, None, None).unwrap();
            saved.push(store.write_screenshot("w1", &slug, &target, png).unwrap());
        }
        assert_eq!(
            saved,
            vec![
                dir.join(".cache/screenshots/components/forms/row/row-900x700.png"),
                dir.join(".cache/screenshots/components/custom/row/row-900x700.png"),
                dir.join(".cache/screenshots/ui_kits/app/row-900x700.png"),
            ]
        );
        assert_eq!(std::fs::read(&saved[0]).unwrap(), b"forms");
        assert_eq!(std::fs::read(&saved[1]).unwrap(), b"custom");
    }

    #[test]
    fn a_small_screenshot_with_something_painted_is_not_blank() {
        // The ghost button at 400x160 as the app captured it: 4996 bytes.
        let ghost = include_bytes!("../fixtures/screenshots/ghost-400x160.png");
        assert_eq!(ghost.len(), 4996);
        assert!(!is_blank(ghost));
    }

    #[test]
    fn a_screenshot_where_nothing_was_painted_is_blank() {
        // A 400x160 card that never painted: 1613 bytes, every pixel the page's.
        let never_painted = include_bytes!("../fixtures/screenshots/blank-400x160.png");
        assert_eq!(never_painted.len(), 1613);
        assert!(is_blank(never_painted));
    }

    #[test]
    fn a_screenshot_at_or_over_5_kb_is_not_blank_and_not_decoded() {
        // Not a PNG at all: decoded, it would count as blank.
        assert!(!is_blank(&[0u8; 5 * 1024]));
        assert!(!is_blank(&[0u8; 6 * 1024]));
    }

    #[test]
    fn a_small_screenshot_that_does_not_decode_is_blank() {
        assert!(is_blank(b"\x89PNG\r\n\x1a\nnot a picture"));
        assert!(is_blank(b""));
    }

    /// A PNG built by hand: the signature, an IHDR, one IDAT holding `raw`
    /// in a zlib stream of stored (uncompressed) blocks, and IEND. `cut`
    /// leaves out the zlib stream's end, so its data stops short.
    fn png_by_hand(width: u32, height: u32, depth: u8, color_type: u8, interlaced: bool, raw: &[u8], cut: bool) -> Vec<u8> {
        fn crc32(bytes: &[u8]) -> u32 {
            let mut c = !0u32;
            for b in bytes {
                c ^= u32::from(*b);
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
            !c
        }
        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
            out.extend((data.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend(kind);
            out.extend(data);
            let crc = crc32(&out[start..]);
            out.extend(crc.to_be_bytes());
        }
        let mut zlib = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(0xFFFF).collect();
        for (i, block) in blocks.iter().enumerate() {
            let last = !cut && i + 1 == blocks.len();
            zlib.push(u8::from(last));
            let len = block.len() as u16;
            zlib.extend(len.to_le_bytes());
            zlib.extend((!len).to_le_bytes());
            zlib.extend(*block);
        }
        if !cut {
            let (mut a, mut b) = (1u32, 0u32);
            for x in raw {
                a = (a + u32::from(*x)) % 65521;
                b = (b + a) % 65521;
            }
            zlib.extend(((b << 16) | a).to_be_bytes());
        }
        let mut ihdr = Vec::new();
        ihdr.extend(width.to_be_bytes());
        ihdr.extend(height.to_be_bytes());
        ihdr.extend([depth, color_type, 0, 0, u8::from(interlaced)]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &zlib);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    /// An 8-bit grey picture's rows as Adam7 lays them out, pass by pass,
    /// each row after its filter byte 0.
    fn grey_adam7(width: u32, height: u32, grey: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let passes = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
        let mut raw = Vec::new();
        for (x0, y0, dx, dy) in passes {
            if x0 >= width || y0 >= height {
                continue;
            }
            for y in (y0..height).step_by(dy) {
                raw.push(0);
                raw.extend((x0..width).step_by(dx).map(|x| grey(x, y)));
            }
        }
        raw
    }

    /// Rows of 8-bit grey, each after its filter byte 0.
    fn grey_rows(rows: &[&[u8]]) -> Vec<u8> {
        rows.iter().flat_map(|row| std::iter::once(0).chain(row.iter().copied())).collect()
    }

    const GREY: u8 = 0;
    const RGBA: u8 = 6;
    const HUGE: u32 = (1 << 31) - 1;

    #[test]
    fn a_small_screenshot_claiming_a_huge_picture_is_blank() {
        // 100000 x 100000 RGBA claimed in the header, ten bytes of data.
        let huge = png_by_hand(100_000, 100_000, 8, RGBA, false, &[0; 10], true);
        assert!(huge.len() < BLANK_BELOW);
        assert!(is_blank(&huge));
    }

    #[test]
    fn a_header_with_a_huge_width_is_blank_at_once() {
        let started = std::time::Instant::now();
        assert!(is_blank(&png_by_hand(HUGE, 1, 16, RGBA, false, &[0; 10], true)));
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "{:?}", started.elapsed());
    }

    #[test]
    fn a_header_with_a_huge_height_is_blank() {
        // The first two rows differ: read row by row, it would not be blank.
        let rows = grey_rows(&[&[0], &[255]]);
        assert!(is_blank(&png_by_hand(1, HUGE, 8, GREY, false, &rows, false)));
    }

    #[test]
    fn a_header_with_a_height_just_over_16384_is_blank() {
        let rows = grey_rows(&[&[0], &[255]]);
        assert!(is_blank(&png_by_hand(1, 16_385, 8, GREY, false, &rows, false)));
    }

    #[test]
    fn a_header_with_both_sides_huge_is_blank() {
        // 4000000 x (2^31 - 1) 16-bit RGBA, about 69 PB: each row fits the
        // decoder's limits, so only sizing the whole picture up front fails.
        assert!(is_blank(&png_by_hand(4_000_000, HUGE, 16, RGBA, false, &[0; 10], true)));
    }

    #[test]
    fn a_header_with_sides_under_16384_but_over_8192_squared_pixels_is_blank() {
        // 4097 x 16384 is just over 8192 x 8192. Its first row differs from
        // itself: read row by row, it would not be blank.
        let mut first = vec![0u8; 4097];
        first[1] = 255;
        let rows = grey_rows(&[&first]);
        let png = png_by_hand(4097, 16_384, 8, GREY, false, &rows, false);
        assert!(png.len() < BLANK_BELOW);
        assert!(is_blank(&png));
    }

    #[test]
    fn a_uniform_screenshot_whose_data_stops_short_is_blank() {
        let rows = grey_rows(&[&[7; 4], &[7; 4]]);
        // Four rows claimed, two given, the zlib stream cut before its end.
        let mut png = png_by_hand(4, 4, 8, GREY, false, &rows, true);
        assert!(is_blank(&png));
        // Cut inside the IDAT too, with IEND gone.
        png.truncate(png.len() - 16);
        assert!(is_blank(&png));
    }

    #[test]
    fn a_screenshot_differing_only_in_its_last_pixel_is_not_blank() {
        let rows = grey_rows(&[&[7, 7, 7], &[7, 7, 7], &[7, 7, 8]]);
        assert!(!is_blank(&png_by_hand(3, 3, 8, GREY, false, &rows, false)));
        let rows = grey_rows(&[&[7, 7, 7], &[7, 7, 7], &[7, 7, 7]]);
        assert!(is_blank(&png_by_hand(3, 3, 8, GREY, false, &rows, false)));
    }

    #[test]
    fn an_interlaced_screenshot_is_blank_only_when_every_pixel_is_the_first() {
        let uniform = png_by_hand(8, 8, 8, GREY, true, &grey_adam7(8, 8, |_, _| 200), false);
        assert!(is_blank(&uniform));
        // One pixel away from (0,0), in the last Adam7 pass.
        let one_off = png_by_hand(8, 8, 8, GREY, true, &grey_adam7(8, 8, |x, y| if (x, y) == (5, 3) { 10 } else { 200 }), false);
        assert!(!is_blank(&one_off));
    }
}
