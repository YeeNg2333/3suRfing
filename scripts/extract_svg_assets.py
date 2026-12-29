#!/usr/bin/env python3
"""Generate assets/ui/hero_isometric.svg and monochrome UI icons for 3suRfing."""

from __future__ import annotations

import pathlib
import xml.etree.ElementTree as ET

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE_SVG = REPO_ROOT / "docs" / "ui-design" / "Untitled.svg"
OUT_DIR = REPO_ROOT / "assets" / "ui"
ICONS_DIR = OUT_DIR / "icons"

SVG_NS = "http://www.w3.org/2000/svg"
ET.register_namespace("", SVG_NS)

# Verbatim clip2_0_1 isometric schematic (384x310, origin shifted by -36, -257)
# extracted from docs/ui-design/Untitled.svg so the generator works even when
# the large raw Figma export is not checked into the repo.
HERO_ISOMETRIC_SVG = """<svg xmlns="http://www.w3.org/2000/svg" width="384" height="310" viewBox="0 0 384 310" fill="none">
<g transform="translate(-36 -257)">
<path d="M36 302V282H60M396 282H419V302M36 509V529H60M396 529H419V509" stroke="#55584D"/>
<path opacity="0.45" d="M43 282H71M385 282H413M43 529H71M385 529H413" stroke="#55584D"/>
<path d="M229 325L61 405" stroke="#41443B"/>
<path d="M229 325L397 405" stroke="#41443B"/>
<path d="M250 335L82 415" stroke="#41443B"/>
<path d="M208 335L376 415" stroke="#41443B"/>
<path d="M271 345L103 425" stroke="#41443B"/>
<path d="M187 345L355 425" stroke="#41443B"/>
<path d="M292 355L124 435" stroke="#41443B"/>
<path d="M166 355L334 435" stroke="#41443B"/>
<path d="M313 365L145 445" stroke="#41443B"/>
<path d="M145 365L313 445" stroke="#41443B"/>
<path d="M334 375L166 455" stroke="#41443B"/>
<path d="M124 375L292 455" stroke="#41443B"/>
<path d="M355 385L187 465" stroke="#41443B"/>
<path d="M103 385L271 465" stroke="#41443B"/>
<path d="M376 395L208 475" stroke="#41443B"/>
<path d="M82 395L250 475" stroke="#41443B"/>
<path d="M397 405L229 485" stroke="#41443B"/>
<path d="M61 405L229 485" stroke="#41443B"/>
<path d="M134.5 390L166 375L229 405L285.7 432L342.4 405" stroke-width="1.35" stroke="#D7D150"/>
<path d="M226.9 354L281.5 380L229 405L170.2 433L216.4 455" stroke-width="1.35" stroke="#D7D150"/>
<path d="M226.9 343L250 354L226.9 365L203.8 354L226.9 343Z" stroke-linejoin="round" stroke="#4A4C42"/>
<path d="M250 344L226.9 355V365L250 354V344Z" fill="#2B2D27" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M226.9 355L203.8 344V354L226.9 365V355Z" fill="#35382E" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M226.9 333L250 344L226.9 355L203.8 344L226.9 333Z" fill="#44483B" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M342.4 394L365.5 405L342.4 416L319.3 405L342.4 394Z" stroke-linejoin="round" stroke="#4A4C42"/>
<path d="M365.5 395L342.4 406V416L365.5 405V395Z" fill="#2B2D27" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M342.4 406L319.3 395V405L342.4 416V406Z" fill="#35382E" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M342.4 384L365.5 395L342.4 406L319.3 395L342.4 384Z" fill="#44483B" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M134.5 377.6L160.54 390L134.5 402.4L108.46 390L134.5 377.6Z" stroke-linejoin="round" stroke="#4A4C42"/>
<path d="M160.54 377L134.5 389.4V402.4L160.54 390V377Z" fill="#2B2D27" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M134.5 389.4L108.46 377V390L134.5 402.4V389.4Z" fill="#35382E" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M134.5 364.6L160.54 377L134.5 389.4L108.46 377L134.5 364.6Z" fill="#44483B" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M229 381.4L278.56 405L229 428.6L179.44 405L229 381.4Z" stroke-linejoin="round" stroke="#4A4C42"/>
<path d="M278.56 382L229 405.6V428.6L278.56 405V382Z" fill="#454522" stroke-linejoin="round" stroke="#F4EC41"/>
<path d="M229 405.6L179.44 382V405L229 428.6V405.6Z" fill="#65602B" stroke-linejoin="round" stroke="#F4EC41"/>
<path d="M229 358.4L278.56 382L229 405.6L179.44 382L229 358.4Z" fill="#DEDA51" stroke-linejoin="round" stroke="#F4EC41"/>
<path d="M216.4 442.6L242.44 455L216.4 467.4L190.36 455L216.4 442.6Z" stroke-linejoin="round" stroke="#4A4C42"/>
<path d="M242.44 442L216.4 454.4V467.4L242.44 455V442Z" fill="#2B2D27" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M216.4 454.4L190.36 442V455L216.4 467.4V454.4Z" fill="#35382E" stroke-linejoin="round" stroke="#777B6B"/>
<path d="M216.4 429.6L242.44 442L216.4 454.4L190.36 442L216.4 429.6Z" fill="#44483B" stroke-linejoin="round" stroke="#777B6B"/>
<path opacity="0.55" d="M229 377V375.5M229 329V330.5M229 335.5V338.5M229 343.5V346.5M229 351.5V354.5M229 359.5V362.5M229 367.5V370.5" stroke-linecap="round" stroke="#F4EC41"/>
<path d="M204 309C220.667 296.333 237.333 296.333 254 309M212 318C223.333 309.333 234.667 309.333 246 318M221 327C226.333 323 231.667 323 237 327" stroke-width="2.5" stroke-linecap="round" stroke="#F4EC41"/>
<path d="M229 337C230.105 337 231 336.105 231 335C231 333.895 230.105 333 229 333C227.895 333 227 333.895 227 335C227 336.105 227.895 337 229 337Z" fill="#F4EC41"/>
<path opacity="0.32" d="M263.986 312.016C263.995 312.343 264 312.671 264 313C264 313.329 263.995 313.657 263.986 313.984M263.511 307.134C263.401 306.486 263.274 305.844 263.13 305.208M261.707 300.514C261.473 299.901 261.222 299.296 260.955 298.701M258.639 294.377C258.29 293.822 257.926 293.278 257.547 292.745M254.433 288.955C253.983 288.48 253.52 288.017 253.045 287.567M249.255 284.453C248.722 284.074 248.178 283.71 247.623 283.361M243.299 281.045C242.704 280.778 242.099 280.527 241.486 280.293M236.792 278.87C236.156 278.726 235.514 278.599 234.866 278.489M229.984 278.014C229.657 278.005 229.329 278 229 278C228.671 278 228.343 278.005 228.016 278.014M223.134 278.489C222.486 278.599 221.844 278.726 221.208 278.87M216.514 280.293C215.901 280.527 215.296 280.778 214.701 281.045M210.377 283.361C209.822 283.71 209.278 284.074 208.745 284.453M204.955 287.567C204.48 288.017 204.017 288.48 203.567 288.955M200.453 292.745C200.074 293.278 199.71 293.822 199.361 294.377M197.045 298.701C196.778 299.296 196.527 299.901 196.293 300.514M194.87 305.208C194.726 305.844 194.599 306.486 194.489 307.134M194.014 312.016C194.005 312.343 194 312.671 194 313C194 313.329 194.005 313.657 194.014 313.984M194.489 318.866C194.599 319.514 194.726 320.156 194.87 320.792M196.293 325.486C196.527 326.099 196.778 326.704 197.045 327.299M199.361 331.623C199.71 332.178 200.074 332.722 200.453 333.255M203.567 337.045C204.017 337.52 204.48 337.983 204.955 338.433M208.745 341.547C209.278 341.926 209.822 342.29 210.377 342.639M214.701 344.955C215.296 345.222 215.901 345.473 216.514 345.707M221.208 347.13C221.844 347.274 222.486 347.401 223.134 347.511M228.016 347.986C228.343 347.995 228.671 348 229 348C229.329 348 229.657 347.995 229.984 347.986M234.866 347.511C235.514 347.401 236.156 347.274 236.792 347.13M241.486 345.707C242.099 345.473 242.704 345.222 243.299 344.955M247.623 342.639C248.178 342.29 248.722 341.926 249.255 341.547M253.045 338.433C253.52 337.983 253.983 337.52 254.433 337.045M257.547 333.255C257.926 332.722 258.29 332.178 258.639 331.623M260.955 327.299C261.222 326.704 261.473 326.099 261.707 325.486M263.13 320.792C263.274 320.156 263.401 319.514 263.511 318.866" stroke-linecap="round" stroke="#F4EC41"/>
<path d="M51 362H59V363H51V362ZM55 358H56V366H55V358ZM396 443H404V444H396V443ZM400 439H401V447H400V439Z" fill="#A7AA9B"/>
<path d="M44 547H61L55 555H38L44 547ZM66 547H73L67 555H60L66 547ZM78 547H85L79 555H72L78 547Z" fill="#F4EC41"/>
<path d="M358 544H357V558H358V544Z" fill="#777A6D"/>
<path d="M365 544H362V558H365V544Z" fill="#777A6D"/>
<path d="M369 544H367V558H369V544Z" fill="#777A6D"/>
<path d="M377 544H372V558H377V544Z" fill="#777A6D"/>
<path d="M379 544H377V558H379V544Z" fill="#777A6D"/>
<path d="M383 544H382V558H383V544Z" fill="#777A6D"/>
<path d="M391 544H387V558H391V544Z" fill="#777A6D"/>
<path d="M394 544H392V558H394V544Z" fill="#777A6D"/>
<path d="M398 544H397V558H398V544Z" fill="#777A6D"/>
<path d="M405 544H402V558H405V544Z" fill="#777A6D"/>
<path d="M409 544H407V558H409V544Z" fill="#777A6D"/>
</g>
</svg>
"""

# Monochrome icons drawn with #1B1D18 so GPUI's svg().text_color(...) tints them cleanly.
ICONS: dict[str, str] = {
    "wifi.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="15" height="15" viewBox="0 0 15 15" fill="none">
  <path d="M1.25 5.4375C3.0087 3.9845 5.2187 3.1896 7.5 3.1896C9.7813 3.1896 11.9913 3.9845 13.75 5.4375M3.375 7.5C4.5377 6.5453 5.9955 6.0234 7.5 6.0234C9.0045 6.0234 10.4623 6.5453 11.625 7.5M5.375 9.5625C5.971 9.0641 6.7231 8.7911 7.5 8.7911C8.2769 8.7911 9.029 9.0641 9.625 9.5625" stroke="#1B1D18" stroke-width="1.4875" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="7.5" cy="11.875" r="0.75" fill="#1B1D18"/>
</svg>
""",
    "user.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <circle cx="10" cy="6.75" r="3" stroke="#1B1D18" stroke-width="1.5"/>
  <path d="M4.25 16.25C4.25 13.6266 6.82436 11.5 10 11.5C13.1756 11.5 15.75 13.6266 15.75 16.25" stroke="#1B1D18" stroke-width="1.5" stroke-linecap="round"/>
</svg>
""",
    "lock.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <rect x="4.25" y="9" width="11.5" height="7.75" rx="1.25" stroke="#1B1D18" stroke-width="1.5"/>
  <path d="M6.75 9V6.75C6.75 4.95507 8.20507 3.5 10 3.5C11.7949 3.5 13.25 4.95507 13.25 6.75V9" stroke="#1B1D18" stroke-width="1.5" stroke-linecap="round"/>
  <circle cx="10" cy="12.875" r="1" fill="#1B1D18"/>
</svg>
""",
    "eye.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <path d="M2.25 10C3.85 6.75 6.65 5 10 5C13.35 5 16.15 6.75 17.75 10C16.15 13.25 13.35 15 10 15C6.65 15 3.85 13.25 2.25 10Z" stroke="#1B1D18" stroke-width="1.5" stroke-linejoin="round"/>
  <circle cx="10" cy="10" r="2.25" stroke="#1B1D18" stroke-width="1.5"/>
</svg>
""",
    "eye-off.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <path d="M3 3L17 17" stroke="#1B1D18" stroke-width="1.5" stroke-linecap="round"/>
  <path d="M8.3 5.25C8.85 5.08 9.42 5 10 5C13.35 5 16.15 6.75 17.75 10C17.07 11.38 16.12 12.5 14.95 13.34M11.65 14.77C11.12 14.92 10.57 15 10 15C6.65 15 3.85 13.25 2.25 10C2.96 8.56 3.97 7.39 5.2 6.55" stroke="#1B1D18" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
""",
    "arrow-right.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none">
  <path d="M3.25 9H14.5M10 4.5L14.5 9L10 13.5" stroke="#1B1D18" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
""",
    "headset.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <path d="M4 11V9.5C4 6.18629 6.68629 3.5 10 3.5C13.3137 3.5 16 6.18629 16 9.5V11" stroke="#1B1D18" stroke-width="1.5" stroke-linecap="round"/>
  <rect x="3" y="10.5" width="3" height="4.5" rx="1" stroke="#1B1D18" stroke-width="1.4"/>
  <rect x="14" y="10.5" width="3" height="4.5" rx="1" stroke="#1B1D18" stroke-width="1.4"/>
  <path d="M15.5 15V15.5C15.5 16.6046 14.6046 17.5 13.5 17.5H10.5" stroke="#1B1D18" stroke-width="1.4" stroke-linecap="round"/>
</svg>
""",
    "chevron-right.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none">
  <path d="M6.75 4.25L11.5 9L6.75 13.75" stroke="#1B1D18" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
""",
    "hero-wifi-arc-1.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="384" height="310" viewBox="0 0 384 310" fill="none">
  <g transform="translate(-36 -257)">
    <path d="M221 327C226.333 323 231.667 323 237 327" stroke="#1B1D18" stroke-width="2.5" stroke-linecap="round"/>
  </g>
</svg>
""",
    "hero-wifi-arc-2.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="384" height="310" viewBox="0 0 384 310" fill="none">
  <g transform="translate(-36 -257)">
    <path d="M212 318C223.333 309.333 234.667 309.333 246 318" stroke="#1B1D18" stroke-width="2.5" stroke-linecap="round"/>
  </g>
</svg>
""",
    "hero-wifi-arc-3.svg": """<svg xmlns="http://www.w3.org/2000/svg" width="384" height="310" viewBox="0 0 384 310" fill="none">
  <g transform="translate(-36 -257)">
    <path d="M204 309C220.667 296.333 237.333 296.333 254 309" stroke="#1B1D18" stroke-width="2.5" stroke-linecap="round"/>
  </g>
</svg>
""",
}

ACTIVE_COLOR_MAP: dict[str, str] = {
    "#41443B": "#C7BE2F",
    "#55584D": "#6A651C",
    "#4A4C42": "#8C8524",
    "#2B2D27": "#B9B02A",
    "#35382E": "#CCC334",
    "#44483B": "#DED53B",
    "#777B6B": "#4A4716",
    "#D7D150": "#1B1D18",
    "#454522": "#11130F",
    "#65602B": "#1C1E1A",
    "#DEDA51": "#2C2F27",
    "#F4EC41": "#1B1D18",
    "#A7AA9B": "#525224",
    "#777A6D": "#3F401C",
}


def write_hero_isometric_active(hero_path: pathlib.Path) -> None:
    tree = ET.parse(hero_path)
    root = tree.getroot()
    group = root.find(f"{{{SVG_NS}}}g")
    if group is None:
        raise RuntimeError(f"Expected outer <g> in {hero_path}")

    removed_arcs = 0
    for elem in list(group):
        if elem.attrib.get("d", "").startswith("M204 309"):
            group.remove(elem)
            removed_arcs += 1
            continue
        for attr in ("fill", "stroke"):
            val = elem.attrib.get(attr)
            if val in ACTIVE_COLOR_MAP:
                elem.attrib[attr] = ACTIVE_COLOR_MAP[val]

    if removed_arcs != 1:
        raise RuntimeError(f"Expected to remove 1 static Wi-Fi arc path, removed {removed_arcs}")

    active_path = OUT_DIR / "hero_isometric_active.svg"
    ET.ElementTree(root).write(active_path, encoding="utf-8", xml_declaration=False)
    ET.parse(active_path)
    print(f"wrote {active_path.relative_to(REPO_ROOT)} ({len(list(group))} nodes)")


def extract_hero_isometric() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    out_path = OUT_DIR / "hero_isometric.svg"
    if SOURCE_SVG.exists():
        tree = ET.parse(SOURCE_SVG)
        root = tree.getroot()
        target = None
        for elem in root.iter(f"{{{SVG_NS}}}g"):
            if elem.attrib.get("clip-path") == "url(#clip2_0_1)":
                target = elem
                break
        if target is None:
            raise RuntimeError(f"Could not find clip2_0_1 group in {SOURCE_SVG}")

        out_root = ET.Element(
            f"{{{SVG_NS}}}svg",
            {
                "width": "384",
                "height": "310",
                "viewBox": "0 0 384 310",
                "fill": "none",
            },
        )
        shifted = ET.SubElement(
            out_root,
            f"{{{SVG_NS}}}g",
            {"transform": "translate(-36 -257)"},
        )
        for child in list(target):
            shifted.append(child)
        ET.ElementTree(out_root).write(out_path, encoding="utf-8", xml_declaration=False)
        node_count = len(list(target))
        source_label = str(SOURCE_SVG.relative_to(REPO_ROOT))
    else:
        out_path.write_text(HERO_ISOMETRIC_SVG, encoding="utf-8")
        node_count = len(list(ET.fromstring(HERO_ISOMETRIC_SVG)[0]))
        source_label = "embedded clip2_0_1"

    ET.parse(out_path)
    print(f"wrote {out_path.relative_to(REPO_ROOT)} ({node_count} nodes from {source_label})")
    write_hero_isometric_active(out_path)


def write_icons() -> None:
    ICONS_DIR.mkdir(parents=True, exist_ok=True)
    for name, content in ICONS.items():
        path = ICONS_DIR / name
        path.write_text(content, encoding="utf-8")
        ET.parse(path)
        print(f"wrote {path.relative_to(REPO_ROOT)}")


def main() -> None:
    extract_hero_isometric()
    write_icons()


if __name__ == "__main__":
    main()
