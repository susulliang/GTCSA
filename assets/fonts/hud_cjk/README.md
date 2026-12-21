# HUD CJK subset

`NotoSansCJKsc-HUD-Subset.otf` is the fallback face `engine_render::text` embeds
after the bundled Sansation, so the Chinese street names in the HUD and minimap
render on a machine with no Chinese font installed. It is 54 KB, not the 19 MB
source: it carries only the characters the UI can draw.

| item | value |
| --- | --- |
| source | Noto Sans CJK SC, face 2 of `NotoSansCJK-Regular.ttc` |
| licence | SIL Open Font License 1.1, see [OFL.txt](OFL.txt) |
| upstream | https://github.com/notofonts/noto-cjk |
| charset | every Han character in `crates/GTCSA/src/{hud_view,minimap_data}.rs`, plus ASCII, Latin-1 punctuation, general punctuation, CJK punctuation and fullwidth forms |
| regenerate | `python3 tools/make_hud_cjk_subset.py` (needs `fonttools`) |
| guard | `hud_view::tests::hud_font_renders_every_needed_street_character` fails when a new street name adds a character outside the subset |

The platform CJK font is still read at runtime, but only as an extension for
characters outside the subset; nothing in the shipped UI depends on it.
