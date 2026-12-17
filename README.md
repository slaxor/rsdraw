# drawplus

A small vector drawing program in the style of Draw (and later DrawPlus)
on RISC OS: it reads and writes RISC OS Draw files (filetype &AFF, here
usually `name,aff`), with the RISC OS look and feel from
[wimp](https://git.int.m11s.de/slaxor/wimp).

## Layout

- `lib/` — `drawplus`: Draw file format, rendering (tiny-skia),
  editing, the editor window; toolkit independent
- `gui/` — the `drawplus` binary (winit + softbuffer via `wimp`)

## Use

```sh
drawplus [file,aff...]
drawplus --help        # mouse, tools, keys and commands
```

Menu (middle button) opens the window menu: Misc, Save, Style, Enter
(tools), Select, Transform, Zoom, Grid. The toolbox at the left chooses
tools. Keys and menus can be changed in `~/.config/drawplus/{keys,menus}`
(`$XDG_CONFIG_HOME/drawplus`, on Windows `%APPDATA%\drawplus`), in Zap's
Keys and Menus syntax; the bundled ones are in `lib/assets/`.

Text in RISC OS fonts is drawn with similar system fonts: Homerton as
sans, Trinity as serif, Corpus as monospace, found with `fc-match`
(fontconfig) or, on Windows and macOS, Arial, Times New Roman and Courier
New. Without them text falls back to the bitmap system font.

Sprites, transformed sprites, JPEGs and text areas are drawn; text
areas understand the common escapes (`\F`, `\<n>`, `\C`, `\A`, `\L`,
`\P`, `\M`) and flow into their columns, and are kept unchanged when
saving. Double-click a path to edit its points.

Layers work as in DrawPlus: each object sits on one of 32 layers, stored
in bits 8 to 12 of its object type word, so DrawPlus sees the same
layers. Layer names, hidden and locked layers are kept in an object of
type &4C of drawplus' own (DrawPlus' own settings format is not
published); other programs skip it.

The grid spacing takes any unit (Menu → Grid → Spacing, or `GRIDSPACING
"2.54mm"`, `"0.1in"`); Draw files keep it in centimetres or inches. With
the grid locked, points snap to the grid divided by Divisions (`GRIDDIV
4`: a quarter grid), shown as small dots once they are far enough apart.
Rulers along the top and left and the measurements at the right of the
status line (pointer position, selection size, the step being entered or
dragged with its length and angle) use millimetres unless Menu → Grid →
Units says otherwise. Shift keeps lines, moves and dragged points at
multiples of 45 degrees and makes rectangles and ellipses square.

The object library works as in DrawPlus and Vector, with a pane at the
right of the window showing every library object as a picture. Select on
one picks it up, Select in the drawing places a copy and puts it down,
Adjust places a copy and keeps it in hand; R turns it a quarter
anticlockwise, Shift-R clockwise (Ctrl-T and Shift-Ctrl-T, `TURN`, do the
same, and turn the selection when nothing is in hand); Select on the
picture again or Escape puts it down. Menu on a picture renames or deletes it. Menu →
Library → Add selection stores the selection under a name. The library
is kept in `~/.config/drawplus/library,810` (DrawLib, filetype &810, the
format DrawPlus and Vector use), saved after every change; Load library
uses an old DrawPlus or Vector library instead. With the grid locked a
placed object moves by whole grid steps, so what was on the grid when it
was stored lands on the grid again.

Units, rulers and the library pane belong to the drawing: changing them
changes this drawing only, and they are saved in it, in an object of
type &4D of drawplus' own next to the layer names. Paper, grid and zoom
go in Draw's own options object, as Draw does. Drawings without settings
of their own use the defaults in `~/.config/drawplus/settings`
(millimetres, rulers and library pane shown); Grid → Make default makes
the current drawing's units, rulers, library pane, paper and grid the
defaults, which new drawings start with.

Menu → Misc → Print (Ctrl-P) prints the shown layers on the paper at
true size, so PCB artwork comes out 1:1: drawplus writes a PDF of the
page and hands it to the `print` command of the settings file, `lp -o
print-scaling=none` unless you change it. Menu → Save → Export PDF writes
the same PDF to a file: the paper of the drawing's options, the drawing
where it sits on it, paths as vectors, text as glyph outlines, JPEGs as
they are, nothing compressed.

Menu → Save → Export SVG writes the shown layers as SVG, in points:
paths with their colours, widths, joins, caps and dashes; text and text
areas as outlines of the glyphs drawplus draws (they look the same
without RISC OS fonts, but are no longer text); sprites as embedded PNG,
JPEGs as they are.

## Build & test

```sh
nix develop
just lint
just test
just run some,aff
just render some,aff out.ppm 1200
```

## License

GPL-3.0-only, see [LICENSE](./LICENSE); trademark term and notices in
[NOTICE](./NOTICE). The bundled Spleen font is BSD-2, see
[LICENSE.spleen](./LICENSE.spleen).
