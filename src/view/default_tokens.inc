// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The default token set, made by tools/design-tokens.py from design-tokens.json: not to be edited.
// Included in the function that fills the builder `b`; `rgb` makes a color from bytes.

b.colour("color.accent", rgb(0x00, 0x66, 0xFF), rgb(0x22, 0x79, 0xFB));
b.colour("color.on_accent", rgb(0xFF, 0xFF, 0xFF));
b.colour("color.text", rgb(0x00, 0x00, 0x00), rgb(0xFF, 0xFF, 0xFF));
b.fill("color.text_secondary", {{rgb(0x00, 0x00, 0x00), 0.6f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.6f}});
b.colour("color.tag.1", rgb(0x00, 0x66, 0xFF));
b.colour("color.tag.2", rgb(0x20, 0xD9, 0x1C));
b.colour("color.tag.3", rgb(0x14, 0xDC, 0x4C));
b.colour("color.tag.4", rgb(0x97, 0x47, 0xFF));
b.colour("color.panel", rgb(0xFF, 0xFF, 0xFF), rgb(0x13, 0x14, 0x17));
b.fill("color.outline_panel", {{rgb(0xE2, 0xE2, 0xE2), 1.f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.05f}});
b.colour("color.window_inactive", rgb(0xED, 0xED, 0xED), rgb(0x11, 0x11, 0x11));
b.fill("fill.selection", {{rgb(0x00, 0x00, 0x00), 0.08f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.06f}});
b.fill("fill.section", {{rgb(0x00, 0x66, 0xFF), 0.023f}, {rgb(0x00, 0x00, 0x00), 0.04f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.04f}});
b.fill("fill.button", {{rgb(0x00, 0x00, 0x00), 0.08f}}, {{rgb(0xFF, 0xE9, 0xE9), 0.08f}});
b.fill("fill.field", {{rgb(0x34, 0x34, 0x34), 0.07f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.12f}});
b.fill("fill.pill", {{rgb(0x34, 0x34, 0x34), 0.08f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.06f}});
b.fill("fill.outline", {{rgb(0x00, 0x00, 0x00), 0.15f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.1f}});
b.fill("fill.titlebar_overlay", {{rgb(0x00, 0x00, 0x00), 0.04f}}, {{rgb(0xFF, 0xFF, 0xFF), 0.03f}});
b.opacity("opacity.inactive_content", 0.8f);
b.opacity("opacity.inactive_window_buttons", 0.5f);
b.length("spacing.2", 2.f);
b.length("spacing.4", 4.f);
b.length("spacing.6", 6.f);
b.length("spacing.8", 8.f);
b.length("spacing.10", 10.f);
b.length("spacing.12", 12.f);
b.length("spacing.14", 14.f);
b.length("spacing.16", 16.f);
b.length("spacing.20", 20.f);
b.length("spacing.24", 24.f);
b.length("window_gap", 6.f);
b.length("radius.chip", 4.f);
b.length("radius.cell", 6.f);
b.length("radius.small", 8.f);
b.length("radius.row", 10.f);
b.length("radius.section", 12.f);
b.length("radius.card", 14.f);
b.length("radius.window", 18.f);
b.length("radius.tiled_window", 12.f);
b.length("radius.pill", 9999.f);
b.font_size("font.size.caption", 10.f);
b.font_size("font.size.small", 11.f);
b.font_size("font.size.body", 12.f);
b.font_size("font.size.body_large", 13.f);
b.font_size("font.size.menu", 14.f);
b.font_size("font.size.heading", 15.f);
b.font_size("font.size.title", 20.f);
b.font_size("font.size.display", 26.f);
b.font_weight("font.weight.regular", 400);
b.font_weight("font.weight.medium", 500);
b.font_weight("font.weight.semibold", 600);
b.font_weight("font.weight.bold", 700);
b.font_weight("font.weight.black", 900);
b.shadow("shadow.small", {0.f, 0.f, 4.f, rgb(0x00, 0x00, 0x00), 0.15f});
b.shadow("shadow.window_light", {0.f, 0.f, 12.f, rgb(0x00, 0x00, 0x00), 0.2f});
b.shadow("shadow.window_dark", {0.f, 0.f, 10.f, rgb(0x00, 0x00, 0x00), 0.69f});
b.shadow("shadow.card", {3.f, 3.f, 10.f, rgb(0x00, 0x00, 0x00), 0.08f});
b.shadow("shadow.hairline", {0.f, 0.f, 1.f, rgb(0x00, 0x00, 0x00), 0.25f});
b.shadow("shadow.handle", {0.f, 0.f, 6.f, rgb(0x00, 0x00, 0x00), 0.5f});
b.length("stroke.width", 1.f);
