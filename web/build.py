"""Build the static download page from the checked-out version and its installers."""
import argparse
import json
import re
import shutil
from html import escape
from pathlib import Path
from string import Template

WEB = Path(__file__).resolve().parent
ROOT = WEB.parent
ARCHIVE_PAIRS = [("ZIP", "CBZ"), ("7Z", "CB7"), ("RAR", "CBR"), ("TAR", "CBT")]
PLATFORMS = [
    ("macOS", "Apple Silicon · arm64", "aarch64-apple-darwin.dmg"),
    ("macOS", "Intel · x86_64", "x86_64-apple-darwin.dmg"),
    ("Windows", "x86_64", "x86_64-pc-windows-msvc-Setup.exe"),
]


# Regional editions share their base copy and override local usage.
BASE = {"en-SG": "en-US", "ms-BN": "ms", "zh-SG": "zh-CN"}


def menu_order(locale):
    base = locale.split("-", 1)[0]
    priority = {"zh": 0, "en": 1}.get(base, 2)
    # Keep the default edition first within each pinned group.
    return priority, base, locale not in {"zh-CN", "en-US"}, locale


def load_catalogs():
    catalogs = {
        path.stem: json.loads(path.read_text(encoding="utf-8"))
        for path in sorted((WEB / "i18n").glob("*.json"), key=lambda path: menu_order(path.stem))
    }
    for locale, base in BASE.items():
        catalogs[locale] = {**catalogs[base], **catalogs[locale]}
    for locale, messages in catalogs.items():
        if messages.keys() != catalogs["zh-CN"].keys() or not all(messages.values()):
            raise ValueError(f"Incomplete web translations for {locale}")
    return catalogs


def download_cards(packages, tag, messages):
    cards = []
    for system, cpu, name in packages:
        label = f'<strong dir="ltr">{system}</strong><small dir="ltr">{cpu}</small>'
        if tag:
            extension = Path(name).suffix[1:].upper()
            action = messages["download"].format(ext=f"<bdi>{extension}</bdi>")
            cards.append(f'<a class="card" href="./downloads/{tag}/{name}">{label}<b>{action} ↓</b></a>')
        else:
            cards.append(f'<div class="card">{label}<b>{messages["local_preview"]}</b></div>')
    return "\n".join(cards)


def build():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag")
    parser.add_argument("--packages", type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "dist/site")
    args = parser.parse_args()
    version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
    if args.tag and (args.tag != f"v{version}" or not re.fullmatch(r"v\d+\.\d+\.\d+", args.tag)):
        parser.error(f"tag must match package version v{version} (vX.Y.Z)")
    if bool(args.tag) != bool(args.packages):
        parser.error("--tag and --packages must be supplied together")

    packages = []
    for system, cpu, suffix in PLATFORMS:
        name = f"Webtoon-Viewer-{version}-{suffix}"
        packages.append((system, cpu, name))
        if args.packages:
            source = args.packages / name
            if not source.is_file() or not source.stat().st_size:
                parser.error(f"missing or empty installer: {source}")
            destination = args.output / "downloads" / args.tag
            destination.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, destination / name)
    args.output.mkdir(parents=True, exist_ok=True)
    shutil.copy2(WEB / "style.css", args.output / "style.css")
    shutil.copy2(ROOT / "assets/bitpath.png", args.output / "icon.png")
    shutil.copy2(WEB / "mango-pageant.webp", args.output / "mango-pageant.webp")
    template = Template((WEB / "index.html").read_text(encoding="utf-8"))
    archive_labels = [" / ".join(pair) for pair in ARCHIVE_PAIRS]
    catalogs = load_catalogs()
    for locale, messages in catalogs.items():
        copy = {key: escape(value) for key, value in messages.items()}
        links = []
        for code, catalog in catalogs.items():
            current = ' aria-current="page"' if code == locale else ""
            links.append(
                f'<li><a href="./{code}.html" hreflang="{code}" lang="{code}"'
                f' dir="auto"{current}>{escape(catalog["name"])}</a></li>'
            )
        examples = " · ".join(
            f'<bdi lang="{code}">{escape(catalogs[code]["name"])}</bdi>'
            for code in dict.fromkeys(("en-US", "zh-CN", locale))
        )
        tag = f"<bdi>v{version}</bdi>"
        if not args.tag:
            tag += f' · {copy["preview"]}'
        page = template.substitute(
            copy, locale=locale, direction="rtl" if locale in {"ug", "kk-Arab"} else "ltr",
            filename=f"{locale}.html", language_links="\n".join(links), tag=tag,
            chapter_one=copy["chapter"].format(n=1), chapter_two=copy["chapter"].format(n=2),
            chapter_ten=copy["chapter"].format(n=10), language_count=len(catalogs),
            language_examples=examples,
            archive_count=sum(map(len, ARCHIVE_PAIRS)),
            archive_formats=" · ".join(archive_labels),
            archive_items="".join(f"<li>{label}</li>" for label in archive_labels),
            cards=download_cards(packages, args.tag, copy),
        )
        (args.output / f"{locale}.html").write_text(page, encoding="utf-8")
        if locale == "en-US":
            (args.output / "index.html").write_text(page, encoding="utf-8")


if __name__ == "__main__":
    build()
