"""Generate the txtkit logo kit SVGs into <root>/branding/svg."""
import pathlib, sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from ttf import Font

ROOT = pathlib.Path(sys.argv[1])
SVG = ROOT / "svg"
SVG.mkdir(parents=True, exist_ok=True)
FONT = Font(sys.argv[2])  # Hack-Regular.ttf

NAVY, ACCENT, GREY, PAGE = "#14212B", "#35C9A5", "#8A9BA8", "#E6EEF0"
ACCENT_L, GREY_L = "#0E8A6D", "#536470"  # on light backgrounds (darker for contrast)

P_D = "M80 34H118V76H172V110H118V174Q118 188 134 188H172V222H128Q80 222 80 176V110H48V76H80Z"
HEAD = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><title>{t}</title>\n'


def write(name, body, w, h, title="txtkit"):
    (SVG / name).write_text(HEAD.format(w=w, h=h, t=title) + body + "\n</svg>\n", encoding="utf-8")


def symbol(p, page, ox=-40, oy=-33, scale=1.0):
    """t + outlined page, no tile. Content box is 172 x 191 before offset/scale."""
    return (
        f'<g transform="scale({scale}) translate({ox} {oy})">'
        f'<g fill="none" stroke="{page}" stroke-width="8" stroke-linecap="round" stroke-linejoin="round">'
        f'<path d="M76 170V220H208V86L170 48H154"/><path d="M170 48V86H208"/>'
        f'<path d="M156 112H184M156 136H184M108 172H180M108 196H152"/></g>'
        f'<g transform="translate(13 13.7) scale(.62)"><path fill-rule="evenodd" fill="{p}" d="{P_D}"/></g></g>'
    )


SYMS = {
    "light": (ACCENT_L, GREY_L),
    "dark": (ACCENT, GREY),
    "black": ("#000000", "#000000"),
    "white": ("#FFFFFF", "#FFFFFF"),
    "navy": (NAVY, NAVY),
}

for k, (p, g) in SYMS.items():
    write(f"symbol-{k}.svg", symbol(p, g), 172, 191, f"txtkit symbol ({k})")

# ---- wordmark (outlined from Hack, MIT/Bitstream Vera licensed) ----
TEXT = "txtkit"
SIZE = 92
path, tw = FONT.text_path(TEXT, SIZE, 0, 0, tracking=1.5)


def lockup_h(sym, textcol, name):
    gap = 40
    base = 191 / 2 + SIZE * 0.73 / 2  # optical vertical centre on cap height
    w = 172 + gap + tw
    body = symbol(*sym) + f'<path fill="{textcol}" transform="translate({172 + gap} {base:.1f})" d="{path}"/>'
    write(name, body, round(w), 191, "txtkit")


def lockup_s(sym, textcol, name):
    # stacked: symbol centred above the wordmark scaled to the same width as the symbol * 1.9
    k = 0.62
    wt = tw * k
    w = max(172, wt)
    sx = (w - 172) / 2
    tx = (w - wt) / 2
    ty = 191 + 28 + SIZE * k * 0.73
    body = f'<g transform="translate({sx:.1f} 0)">{symbol(*sym)}</g><path fill="{textcol}" transform="translate({tx:.1f} {ty:.1f}) scale({k})" d="{path}"/>'
    write(name, body, round(w), round(ty + 16), "txtkit")


lockup_h(SYMS["light"], NAVY, "lockup-horizontal-light.svg")
lockup_h(SYMS["dark"], "#FFFFFF", "lockup-horizontal-dark.svg")
lockup_h(SYMS["black"], "#000000", "lockup-horizontal-black.svg")
lockup_h(SYMS["white"], "#FFFFFF", "lockup-horizontal-white.svg")
lockup_s(SYMS["light"], NAVY, "lockup-stacked-light.svg")
lockup_s(SYMS["dark"], "#FFFFFF", "lockup-stacked-dark.svg")
write("wordmark-navy.svg", f'<path fill="{NAVY}" transform="translate(0 {SIZE * 0.78:.1f})" d="{path}"/>', round(tw), round(SIZE * 1.0), "txtkit wordmark")

# ---- app icon (tile) and the simplified small-size cut ----
tile = f'<rect width="256" height="256" rx="56" fill="{NAVY}"/>'
big = (
    f'<g fill="none" stroke="{GREY}" stroke-width="8" stroke-linecap="round" stroke-linejoin="round">'
    '<path d="M76 170V220H208V86L170 48H154"/><path d="M170 48V86H208"/><path d="M156 112H184M156 136H184M108 172H180M108 196H152"/></g>'
    f'<g transform="translate(13 13.7) scale(.62)"><path fill-rule="evenodd" fill="{ACCENT}" d="{P_D}"/></g>'
)
write("app-icon.svg", tile + big, 256, 256, "txtkit app icon")
small = (
    f'<g fill="none" stroke="{GREY}" stroke-width="13" stroke-linecap="round" stroke-linejoin="round">'
    '<path d="M80 196V222H214V98L166 50H150"/><path d="M166 50V98H214"/><path d="M122 200H180"/></g>'
    f'<g transform="translate(-6 6) scale(.72)"><path fill-rule="evenodd" fill="{ACCENT}" d="{P_D}"/></g>'
)
write("app-icon-small.svg", tile + small, 256, 256, "txtkit app icon, small-size cut")
print("generated", sorted(p.name for p in SVG.iterdir()))
