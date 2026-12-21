#!/usr/bin/env python3
"""Regenerate src/tabs/player/model_catalog.rs from extracted GTA VI data.

The catalog is derived from the game's own ped metadata and not from any
third-party menu table:

  * `packs.rpf/packs/base/data/metapeds.zmt` is converted with vicerpf to XML.
    Each item carries the 64-bit MM3-64 model hash (`_0xE91FA78E`), the 32-bit
    joaat hash (`_0xACEC22BE` / `_0xFB5833A9`) and ped metadata.
  * `packs.rpf/packs/base/models/metaped_fragments.rpf` is listed with vicerpf;
    its non-ambient fragment names are the animal models absent from
    `metapeds.zmt` (for example `a_c_alligator_01`).
  * A name dictionary is only used to recover model identifier preimages for
    the 64-bit hashes stored in the game data.  Every kept entry is verified:
    mm3_64(identifier) == game 64-bit hash and, for metapeds entries, the game's
    32-bit joaat hash also matches joaat32(identifier).

One-time read-only extraction commands (outputs outside the repo):
  vicerpf convert "G:\\GTA VI\\packs.rpf/packs/base/data/metapeds.zmt" -o <tmp>/metapeds
  vicerpf ls "G:\\GTA VI\\packs.rpf/packs/base/models/metaped_fragments.rpf" > <tmp>/frags.txt

Usage:
  python src/tabs/player/model_catalog_gen.py \
      --metapeds-xml <tmp>/metapeds/.../metapeds.zmt.xml \
      --fragments <tmp>/frags.txt \
      --names <project-local name dictionary> [--names ...] \
      --out src/tabs/player/model_catalog.rs
"""
import argparse
import collections
import os
import re
from pathlib import Path

HUMAN_GROUPS = [
    "Main & Story",
    "City & Street",
    "Work & Services",
    "Law & Emergency",
    "Missions & Events",
]
ANIMAL_GROUPS = [
    "Pets & Farm",
    "Wildlife",
    "Birds",
    "Sea Life",
    "Turtles, Crocs & Frogs",
]
GROUPS = HUMAN_GROUPS + ANIMAL_GROUPS
CHUNK_LIMIT = 64

# --- Hash functions (GTA VI model hashes) -----------------------------------

MASK64 = 0xFFFFFFFFFFFFFFFF
MASK32 = 0xFFFFFFFF


def _rotl64(x, r):
    return ((x << r) | (x >> (64 - r))) & MASK64


def _fmix64(k):
    k ^= k >> 33
    k = (k * 0xFF51AFD7ED558CCD) & MASK64
    k ^= k >> 33
    k = (k * 0xC4CEB9FE1A85EC53) & MASK64
    k ^= k >> 33
    return k


def mm3_64_128(data, seed=0):
    c1, c2 = 0x87C37B91114253D5, 0x4CF5AD432745937F
    h1 = h2 = seed
    n = len(data)
    nblocks = n // 16
    for i in range(nblocks):
        k1 = int.from_bytes(data[i * 16:i * 16 + 8], "little")
        k2 = int.from_bytes(data[i * 16 + 8:i * 16 + 16], "little")
        k1 = (_rotl64((k1 * c1) & MASK64, 31) * c2) & MASK64
        h1 ^= k1
        h1 = (_rotl64(h1, 27) + h2) & MASK64
        h1 = (h1 * 5 + 0x52DCE729) & MASK64
        k2 = (_rotl64((k2 * c2) & MASK64, 33) * c1) & MASK64
        h2 ^= k2
        h2 = (_rotl64(h2, 31) + h1) & MASK64
        h2 = (h2 * 5 + 0x38495AB5) & MASK64
    tail = data[nblocks * 16:]
    k1 = k2 = 0
    for i in range(len(tail) - 1, -1, -1):
        if i >= 8:
            k2 = (k2 << 8) | tail[i]
        else:
            k1 = (k1 << 8) | tail[i]
    if len(tail) > 8:
        k2 = (_rotl64((k2 * c2) & MASK64, 33) * c1) & MASK64
        h2 ^= k2
    if len(tail) > 0:
        k1 = (_rotl64((k1 * c1) & MASK64, 31) * c2) & MASK64
        h1 ^= k1
    h1 ^= n
    h2 ^= n
    h1 = (h1 + h2) & MASK64
    h2 = (h2 + h1) & MASK64
    h1 = _fmix64(h1)
    h2 = _fmix64(h2)
    h1 = (h1 + h2) & MASK64
    h2 = (h2 + h1) & MASK64
    return h1, h2


def model_hash(name):
    return mm3_64_128(name.lower().encode("ascii"))[0]


def joaat32(text):
    h = 0
    for b in text.lower().encode("ascii"):
        h = (h + b) & MASK32
        h = (h + (h << 10)) & MASK32
        h ^= h >> 6
    h = (h + (h << 3)) & MASK32
    h ^= h >> 11
    h = (h + (h << 15)) & MASK32
    return h


# --- Input parsing ----------------------------------------------------------

ANIMAL_PREFIXES = ("crb_", "crm_", "crf_", "crr_", "cra_", "crc_", "cri_")


def is_animal(name):
    return name.startswith(ANIMAL_PREFIXES) or name.startswith("a_c_")


def read_name_dictionary(path):
    """Accepts vicerpf names lists, spawner models.tsv, ped-models.tsv and
    `category|model` lists.  Returns lowercase model identifiers."""
    names = set()
    suffix = Path(path).name.lower()
    for raw in open(path, encoding="utf-8", errors="ignore"):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if suffix == "models.tsv":
            parts = line.split("\t")
            if parts[0] not in ("People", "Animals"):
                continue
            name = parts[-1]
        elif suffix == "ped-models.tsv":
            parts = line.split("\t")
            name = parts[1] if len(parts) > 1 else parts[0]
        elif "|" in line and "peds.txt" in suffix:
            parts = line.split("|")
            name = parts[1] if len(parts) > 1 else line
        else:
            name = line.split("\t")[0].split()[0]
        name = name.strip().lower()
        if name and all(ord(c) < 128 for c in name):
            names.add(name)
    return names


def parse_metapeds(path):
    text = open(path, encoding="utf-8").read()
    items = re.findall(r'<Item type="_0xEB66D086">(.*?)</Item>', text, re.S)
    if not items:
        raise SystemExit("no metapeds items found")

    def field(body, key):
        m = re.search(r'<_0x' + key + r'(?: hex="1")?>([^<]*)</_0x' + key + r'>', body)
        return m.group(1).strip() if m else None

    entries = {}
    for body in items:
        h64 = int.from_bytes(bytes.fromhex(field(body, "E91FA78E")), "little")
        j_le = int(field(body, "FB5833A9"), 16)
        j_be = int(field(body, "ACEC22BE"), 16) if field(body, "ACEC22BE") else 0
        # _0xFB5833A9 stores the little-endian byte image of the joaat value
        # while _0xACEC22BE prints the numeric value.
        j32 = j_be if j_be else int.from_bytes(j_le.to_bytes(4, "little"), "big")
        # vicerpf can resolve these hashes to text or leave numeric values.
        def key32(key):
            value = field(body, key)
            if not value:
                return 0
            return int(value, 16) if value.startswith("0x") else joaat32(value)

        entries[h64] = {"joaat": j32, "name_key": key32("DC3DFE39"),
                        "secondary_key": key32("57134685")}
    return entries


def read_fragments(path):
    names = set()
    for raw in open(path, encoding="utf-8-sig"):
        line = raw.strip()
        if not line:
            continue
        name = line.rsplit("/", 1)[-1]
        if name.endswith(".zft"):
            name = name[:-4]
        name = name.lower()
        if name and not name.startswith("ambient_"):
            names.add(name)
    return names


# --- Grouping and labels ----------------------------------------------------

LAW_WORDS = (
    "cop", "police", "prison", "guard", "sheriff", "swat", "trooper", "ranger",
    "fire", "paramedic", "lifeguard", "coastguard", "security", "military",
    "army", "marine", "fbi", "officer", "parole", "tactical", "patrol",
)


def classify(name):
    if is_animal(name):
        if name.startswith((
            "crm_dog_", "crm_cat_", "crm_cattle_", "crm_horse_", "crm_goat_",
            "crm_sheep_", "crm_pig_", "crm_chicken_", "crb_chicken_",
        )):
            return 5  # Pets & Farm
        if name.startswith((
            "crf_", "crc_", "crm_whale_", "crm_dolphin_", "crm_manatee_",
            "crm_seal_", "a_c_crawfish_", "a_c_shark",
        )):
            return 8  # Sea Life
        if name.startswith(("crr_", "cra_", "a_c_alligator_")):
            return 9  # Reptiles & Amphibians
        if name.startswith(("crb_", "a_c_goose", "a_c_parrot", "a_c_turkey")):
            return 7  # Birds
        return 6  # Wildlife
    if name.startswith(("player_", "cs_")):
        return 0  # Main & Story
    if any(word in name for word in LAW_WORDS):
        return 3  # Law & Emergency
    if name.startswith(("shops_", "ho_", "cti_", "com_", "ag_", "fro_", "sfh_", "ft_")):
        return 2  # Work & Services
    if name.startswith(("m_", "csc_", "cmp_", "ie_", "sws_", "css_", "con_")):
        return 4  # Missions & Events
    return 1  # City & Street


def legacy_label(name):
    tokens = [t for t in name.split("_") if t]
    if name.startswith("a_c_"):
        tokens = tokens[2:]
    elif re.match(r"^cr[a-z]_", name):
        tokens = tokens[1:]
    elif name.startswith("cs_"):
        tokens = tokens[1:]
    elif name.startswith("player_"):
        tokens = ["Player"] + tokens[1:]
    out = []
    for token in tokens:
        if token in ("x", "aa"):
            continue
        if len(token) <= 2:
            out.append(token.upper())
        else:
            out.append(token[0].upper() + token[1:])
    return " ".join(out) or name


# Only split recognizable compounds. Unknown mission codes stay literal.
WORDS = set("""
activewear mature tennis art buyer beach pop swim boat owner casual tourist camper
rv park snowbird gen city hotel staff valet front desk store driver bus
bank teller high mid low food truck bar club strip dancers dancer kitchen
clothing shop tattoo parlour industrial cleaner security guard officer
fire fighter police sheriff paramedic coast life beach gym yoga worker
construction postal delivery night manager restaurant service formal
suit sport player biker dealer street vendor server cab taxi mechanic
deli cafe surf skate board rider pilot airport male female mixed casual
jewelry luxury rural hip stray dog cat american florida shepherd german
retriever golden standard poodle domestic shark whale sea green goose
canada turkey wild turtle snake python burmese snapping water brown white
red blue black yellow crowned coral eastern western tail long short bellied
front back north south common neck beaked spotted wing headed billed
market service assistant shopkeeper guard lab park ranger store owner
business office worker construction uniform formal executive addict retail
cleaning hospital medical restaurant fast food sports racing runner
""".split())


def word_label(token):
    if token.endswith("stray") and token != "stray":
        return "Stray " + word_label(token[:-5])
    compounds = {
        "tecbro": "Tech Bro", "goosecanada": "Canada Goose", "turkeywild": "Wild Turkey",
        "bulldogfrench": "French Bulldog", "catahoulacur": "Catahoula Cur",
        "collieborder": "Border Collie", "foxhoundamerican": "American Foxhound",
        "malinoisbelgian": "Belgian Malinois", "pinscherdoberman": "Doberman Pinscher",
        "poodlestandard": "Standard Poodle", "retrieverlabrador": "Labrador Retriever",
        "shepherdaustralian": "Australian Shepherd", "shepherdgerman": "German Shepherd",
        "terrierbullpitamerican": "American Pit Bull Terrier", "terrieryorkshire": "Yorkshire Terrier",
        "bottlenosecommon": "Common Bottlenose", "shortbeakedcommon": "Common Short-Beaked",
        "pythonburmese": "Burmese Python", "seagreen": "Green Sea",
        "snappingflorida": "Florida Snapping", "softshellflorida": "Florida Softshell",
        "cottonmouthflorida": "Florida Cottonmouth", "coraleastern": "Eastern Coral",
    }
    if token in compounds:
        return compounds[token]
    if token in {"dj", "rv", "tv", "bmx", "swat", "vip", "fbi"}:
        return token.upper()
    if token in WORDS:
        return token.title()
    # Split only if every piece is known.
    parts = {0: []}
    for end in range(1, len(token) + 1):
        for start in range(end):
            if start in parts and token[start:end] in WORDS:
                parts[end] = parts[start] + [word_label(token[start:end])]
                break
    if len(token) in parts:
        return " ".join(parts[len(token)])
    return token.upper() if len(token) <= 2 else token.capitalize()


def display_label(name, data):
    if name.startswith("player_"):
        for lead in ("Lucia", "Jason"):
            if data.get("name_key") == data.get("secondary_key") == joaat32(lead):
                return lead
        return legacy_label(name)
    if name.startswith("cs_"):
        return legacy_label(name)
    tokens = name.split("_")
    sex = {"m": "Male", "f": "Female"}
    if tokens[-1].isdigit():
        tokens.pop()
    gender = ""
    if name.startswith("a_c_"):
        tokens = tokens[2:]
    elif tokens[0] in ("s", "a", "g") and len(tokens) >= 4 and tokens[1] in sex:
        gender = sex[tokens[1]]
        tokens = tokens[3:]
        if len(tokens) > 1 and len(tokens[0]) == 2:
            tokens.pop(0)
    else:
        tokens = tokens[1:]
        if len(tokens) > 1 and tokens[-1] in sex:
            gender = sex[tokens.pop()]
    words = [word_label(t) for t in tokens if t not in ("", "mixed", "x")]
    if not words:
        return legacy_label(name)
    if is_animal(name) and len(words) == 2:
        species, kind = words
        if species in ("Dog", "Cat"):
            words = [species + " - " + kind]
        else:
            words = [kind, species]
    return " ".join(words) + (f" ({gender})" if gender else "")


# --- Output -----------------------------------------------------------------

def rust_str(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--metapeds-xml", required=True)
    ap.add_argument("--fragments", required=True)
    ap.add_argument("--names", action="append", default=[])
    ap.add_argument("--out", required=True)
    args = ap.parse_args()

    names = set()
    for path in args.names:
        names.update(read_name_dictionary(path))
    rev = {}
    for name in sorted(names):
        rev.setdefault(model_hash(name), name)

    meta = parse_metapeds(args.metapeds_xml)
    catalog = {}
    hash32_checked = 0
    for h64, data in meta.items():
        name = rev.get(h64)
        if not name:
            continue
        if model_hash(name) != h64:
            continue
        if data["joaat"] and data["joaat"] != joaat32(name):
            continue
        if data["joaat"]:
            hash32_checked += 1
        catalog[h64] = name

    for name in sorted(read_fragments(args.fragments)):
        h64 = model_hash(name)
        if h64 not in catalog:
            catalog[h64] = name

    # Labels are humanised identifiers; keep them unique deterministically.
    labels = {name: legacy_label(name) for name in catalog.values()}
    by_label = collections.defaultdict(list)
    for name, label in labels.items():
        by_label[label].append(name)
    for label, owners in by_label.items():
        if len(owners) > 1:
            for name in owners:
                labels[name] = f"{label} [{name}]"

    rows = []
    for h64, name in catalog.items():
        rows.append((classify(name), labels[name], name, h64))
    rows.sort(key=lambda r: (r[0], r[1].lower(), r[1], r[2]))

    # Freeze original sort order and chunk membership, including collisions.
    display = [display_label(name, meta.get(h64, {})) for _, _, name, h64 in rows]
    totals = collections.Counter(display)
    seen = collections.Counter()
    for i, (group, _, name, h64) in enumerate(rows):
        label = display[i]
        seen[label] += 1
        if totals[label] > 1:
            label = f"{label} #{seen[label]}"
        rows[i] = (group, label, name, h64)

    group_counts = [0] * len(GROUPS)
    for group, *_ in rows:
        group_counts[group] += 1

    chunks = []
    group_chunks = []
    # rows are already sorted by (group, label)
    for group, group_name in enumerate(GROUPS):
        members = [r for r in rows if r[0] == group]
        parts = max(1, (len(members) + CHUNK_LIMIT - 1) // CHUNK_LIMIT)
        group_chunks.append((len(chunks), parts))
        arena = "HUMANS" if group < 5 else "ANIMALS"
        for part in range(parts):
            start = part * CHUNK_LIMIT
            end = min(len(members), start + CHUNK_LIMIT)
            name = f"{group_name} {part + 1}/{parts}"
            heading = (
                f"MODS / PLAYER / LOOK / MODEL CHANGER / {arena} / {group_name.upper()} / "
                f"PART {part + 1}"
            ).replace("&", "&")
            chunks.append({
                "group": group,
                "part": part + 1,
                "parts": parts,
                "start_index": None,
                "start": start,
                "len": end - start,
                "token": f"ModelChangerG{group}P{part + 1}",
                "name": name,
                "heading": heading,
            })

    # Convert per-group offsets into global row indices.
    group_base = []
    acc = 0
    for count in group_counts:
        group_base.append(acc)
        acc += count
    for chunk in chunks:
        chunk["start_index"] = group_base[chunk["group"]] + chunk["start"]

    out = []
    out.append("//! Generated ped model catalog for Player > Look > Model Changer. DO NOT EDIT BY HAND.")
    out.append("//! Regenerate with `python src/tabs/player/model_catalog_gen.py` from extracted GTA VI data")
    out.append(f"//! (`metapeds.zmt` + `metaped_fragments.rpf`); {len(rows)} models, {hash32_checked} cross-checked against")
    out.append("//! the game's 32-bit joaat field as well as MM3-64. No third-party menu table is used.")
    out.append("")
    out.append(f"pub(crate) const GROUP_COUNT: usize = {len(GROUPS)};")
    out.append(f"pub(crate) const HUMAN_GROUP_COUNT: usize = {len(HUMAN_GROUPS)};")
    names_rs = ", ".join(rust_str(g) for g in GROUPS)
    out.append(f"pub(crate) const GROUP_NAMES: [&str; GROUP_COUNT] = [{names_rs}];")
    counts_rs = ", ".join(str(c) for c in group_counts)
    out.append(f"pub(crate) const GROUP_COUNTS: [usize; GROUP_COUNT] = [{counts_rs}];")
    gc_rs = ", ".join(f"({s}, {c})" for s, c in group_chunks)
    out.append(f"pub(crate) const GROUP_CHUNKS: [(usize, usize); GROUP_COUNT] = [{gc_rs}];")
    out.append("")
    out.append("#[derive(Clone, Copy, Debug)]")
    out.append("pub(crate) struct ModelDef {")
    out.append("    pub(crate) id: &'static str,")
    out.append("    pub(crate) label: &'static str,")
    out.append("    pub(crate) hash: u64,")
    out.append("    pub(crate) group: u8,")
    out.append("}")
    out.append("")
    out.append("#[derive(Clone, Copy, Debug)]")
    out.append("pub(crate) struct ChunkSpec {")
    out.append("    pub(crate) group: u8,")
    out.append("    pub(crate) part: u16,")
    out.append("    pub(crate) parts: u16,")
    out.append("    pub(crate) start: usize,")
    out.append("    pub(crate) len: usize,")
    out.append("    pub(crate) token: &'static str,")
    out.append("    pub(crate) name: &'static str,")
    out.append("    pub(crate) heading: &'static str,")
    out.append("}")
    out.append("")
    out.append(f"pub(crate) const CHUNK_COUNT: usize = {len(chunks)};")
    out.append("pub(crate) const CHUNKS: [ChunkSpec; CHUNK_COUNT] = [")
    for chunk in chunks:
        out.append(
            "    ChunkSpec { group: %d, part: %d, parts: %d, start: %d, len: %d, token: %s, name: %s, heading: %s },"
            % (
                chunk["group"], chunk["part"], chunk["parts"], chunk["start_index"],
                chunk["len"], rust_str(chunk["token"]), rust_str(chunk["name"]),
                rust_str(chunk["heading"]),
            )
        )
    out.append("];")
    out.append("")
    out.append(f"pub(crate) static MODELS: [ModelDef; {len(rows)}] = [")
    for group, label, name, h64 in rows:
        out.append(
            "    ModelDef { id: %s, label: %s, hash: 0x%016X, group: %d },"
            % (rust_str(name), rust_str(label), h64, group)
        )
    out.append("];")
    out.append("")
    Path(args.out).write_text("\n".join(out), encoding="utf-8")
    print(
        f"wrote {args.out}: {len(rows)} models, {len(chunks)} chunk pages, "
        f"groups={group_counts}, hash32_checked={hash32_checked}"
    )


if __name__ == "__main__":
    main()
