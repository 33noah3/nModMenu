#!/usr/bin/env python3
"""Regenerate src/tabs/player/clothing_data.rs (and optionally clothing_names.rs)
from extracted GTA VI data.

The script only reads extracted, read-only copies of game files.  See the
header it writes into clothing_data.rs for the one-time vicerpf commands.
"""
import argparse
import collections
import json
import os
import re
import struct
import xml.etree.ElementTree as ET


# ---------------------------------------------------------------------------
# Existing player kit categories (preserved verbatim for the original 12
# Look types; see the task 63 history in git).
# ---------------------------------------------------------------------------

# (kind index, rust const suffix, fallback singular label, [kit category hashes])
OLD_KINDS = [
    (1, "TOPS", "Top", [0x640FA6A8, 0x3F50F104, 0xA997270C, 0xA87ECFC9,
                       0xB7174333, 0x1B3E549C, 0x70D4BE6A, 0x690FFEE0, 0xB82D0DBA, 0x34596CE1]),
    (2, "BOTTOMS", "Bottom", [0x1D4C528A, 0x917311A8, 0xA0E3AB7F, 0x768BC00A]),
    (3, "SHOES", "Shoes", [0xD7C6BADD, 0x777EC6EF]),
    (4, "ACCESSORIES", "Accessory", [0x9925C067, 0x119F1244, 0xD49A5421, 0x7A4CDFC3,
                                     0xAA762282, 0x1B2AE76C, 0xEABE0032, 0xBCC9A791,
                                     0xA0D27180, 0x284F1925, 0x7FE84E9E, 0x7939AA29,
                                     0xE42FA6F7, 0xC612EE21, 0x5FC29285, 0x6BC93976,
                                     0x9EE0C21A]),
    (5, "HATS", "Hat", [0x9925C067, 0x119F1244]),
    (6, "GLASSES", "Glasses", [0xD49A5421, 0x7A4CDFC3, 0xAA762282]),
    (7, "GLOVES", "Gloves", [0xEABE0032]),
    (8, "BAGS", "Bag", [0x6BC93976, 0xA0D27180, 0x9EE0C21A]),
    (9, "JEWELLERY", "Jewellery", [0x284F1925, 0x5FC29285, 0x7FE84E9E, 0x7939AA29,
                                   0xE42FA6F7, 0xC612EE21, 0x30A19102, 0x1B2AE76C]),
    (10, "MASKS", "Mask", [0x7505EF42, 0xB8F8D0AE]),
    (11, "SOCKS", "Socks", [0x7B420F92]),
    (12, "HAIR", "Hair", [0x864B03AE]),
]

# New clothing categories (appended after the original 12 so existing kinds,
# indices, tokens and favourites stay valid).
# (kind index, rust const suffix, display label, fallback singular label, [kit category hashes])
NEW_KINDS = [
    (13, "DRESSES", "Dresses", "Dress", [0xE067789F]),
    (14, "COVERALLS", "Coveralls", "Coveralls", [0xAC82AD6B, 0x596DBAB8]),
    (15, "SWIMSUITS", "Swimsuits", "Swimsuit", [0x1FA32872, 0xB26E035D]),
    (16, "VESTS", "Vests & Gilets", "Vests & Gilets", [0xAC641C9A, 0x485EE834, 0xE06D30CE]),
    (17, "BODY_ARMOR", "Body Armor", "Body Armor", [0xF8BB65BE, 0x8E88BCDE, 0x23858DCE, 0x62835DE4]),
    (18, "HEADPHONES", "Headphones", "Headphones", [0xBCC9A791]),
]

# Additional kit categories folded into existing Look types (new sub pages are
# appended after the preserved pages).
EXTRA_KIND_CATS = {
    1: [0x76F0E272],    # aprons
    8: [0x36F78B53],    # bag straps
    10: [0xBF718B3A],   # face wraps
}

KINDS = [
    (kind, const, const.title(), generic, cats)
    for kind, const, generic, cats in OLD_KINDS
] + NEW_KINDS

# Preserved PAGES prefix (all 128 pages from the previous generated catalog,
# including the task-113 hair placeholder pages).  Page ids/tokens/favourites
# stay stable; every new page is appended after this block.
PRESERVED_PAGES = [
    (1, ""), (1, "Bras"), (1, "Crop Tops"), (1, "Football Jerseys"),
    (1, "Halter Neck Tops"), (1, "Hoodies"), (1, "Jackets"),
    (1, "Long Sleeve Tops"), (1, "Shirts"), (1, "Sports Bras"),
    (1, "Sweatshirts"), (1, "T-Shirts"), (1, "Tank Tops"), (1, "Other Tops"),
    (2, ""), (2, "Cargo Pants"), (2, "Cargo Shorts"), (2, "Denim Shorts"),
    (2, "Jeans"), (2, "Leather Pants"), (2, "Mini Skirts"), (2, "Mom Jeans"),
    (2, "Pants"), (2, "Shorts"), (2, "Skirts"), (2, "Sports Pants"),
    (2, "Sports Shorts"), (2, "Suit Pants"), (2, "Swim Shorts"), (2, "Undies"),
    (3, ""), (3, "90s Sneakers"), (3, "Bargain Sneakers"), (3, "Basic Runners"),
    (3, "Basic Slides"), (3, "Boots"), (3, "Flip Flops"), (3, "Heels"),
    (3, "High Top Sneakers"), (3, "Retro Sneakers"), (3, "Sandals"),
    (3, "Sneakers"), (3, "Tennis Shoes"), (3, "Ugglies"), (3, "Other Shoes"),
    (4, ""), (4, "Anklets"), (4, "Aviators"), (4, "Backpacks"),
    (4, "Baseball Caps"), (4, "Bracelets"), (4, "Earrings"),
    (4, "Flat Brim Caps"), (4, "Gloves"), (4, "Goggles"), (4, "Hats"),
    (4, "Headphones"), (4, "Helmets"), (4, "In-Ear Headphones"),
    (4, "Necklaces"), (4, "Neckwear"), (4, "Over-Ear Headphones"),
    (4, "Piercings"), (4, "Rings"), (4, "Souvenir Baseball Caps"),
    (4, "Spectacles"), (4, "Sunglasses"), (4, "Vintage Eyewear"), (4, "Watches"),
    (5, ""), (5, "Baseball Caps"), (5, "Flat Brim Caps"), (5, "Helmets"),
    (5, "Souvenir Baseball Caps"), (5, "Other Hats"),
    (6, ""), (6, "Aviators"), (6, "Goggles"), (6, "Spectacles"),
    (6, "Sunglasses"), (6, "Vintage Eyewear"),
    (7, ""), (8, ""), (9, ""), (9, "Anklets"), (9, "Bracelets"),
    (9, "Earrings"), (9, "Necklaces"), (9, "Neckwear"), (9, "Piercings"),
    (9, "Rings"), (9, "Watches"), (10, ""), (11, ""), (12, ""),
    (12, "Afro"), (12, "Afro Puff"), (12, "Bob"), (12, "Box Braids"),
    (12, "Bun"), (12, "Buzzcut"), (12, "Caesar"), (12, "Combover"),
    (12, "Cornrows"), (12, "Crew Cut"), (12, "Curtains"), (12, "Dreadlocks"),
    (12, "Dutch Braid"), (12, "Ear Tuck"), (12, "Finger Waves"), (12, "Flow"),
    (12, "Fohawk"), (12, "French Braid"), (12, "Half Bun"), (12, "High Top"),
    (12, "Knot"), (12, "Lob"), (12, "Mohawk"), (12, "Mullet"), (12, "Pigtails"),
    (12, "Pixie"), (12, "Pompadour"), (12, "Ponytail"), (12, "Quiff"),
    (12, "Receding"), (12, "Spiky"), (12, "Topknot"), (12, "Other"),
]

# Character .zkit record tables: (file suffix, const prefix, table start, table end, char hash)
CHARACTERS = [
    ("00", "LUCIA", 0x7A5F0, 0x96160, 0xD058819F),
    ("01", "JASON", 0x9C510, 0xB4928, 0x072B3FF4),
]


def joaat(word):
    h = 0
    for byte in word.lower().encode("ascii"):
        h = ((h + byte) * 1025) & 0xffffffff
        h ^= h >> 6
    h = (h * 9) & 0xffffffff
    return ((h ^ (h >> 11)) * 32769) & 0xffffffff


# Kit category hash -> sub-category label (old slots plus the new types).
SLOTS = {
    joaat(key): (key, label)
    for key, label in [
        ("tanktops", "Tank Top"), ("bras", "Bra"), ("tshirts", "T-Shirt"),
        ("shirts", "Shirt"), ("hoodies", "Hoodie"), ("sweatshirts", "Sweatshirt"),
        ("jackets", "Jacket"), ("pants", "Pants"), ("shorts", "Shorts"),
        ("skirts", "Skirt"), ("undies", "Undies"), ("boots", "Boots"),
        ("hats", "Hat"), ("helmets", "Helmet"), ("shades", "Sunglasses"),
        ("goggles", "Goggles"), ("specs", "Spectacles"), ("gloves", "Gloves"),
        ("bags", "Bag"), ("backpacks", "Backpack"), ("necklaces", "Necklace"),
        ("neckwear", "Neckwear"), ("watches", "Watch"), ("rings", "Ring"),
        ("bracelets", "Bracelet"), ("anklets", "Anklet"), ("piercings", "Piercing"),
        ("masks", "Mask"), ("bandanas", "Bandana"), ("headphones", "Headphones"),
        # New categories / kit categories.
        ("dress", "Dress"), ("fullbody", "Coveralls"), ("costume", "Costume"),
        ("swimsuit", "Swimsuit"), ("lingerie", "Lingerie"), ("gilets", "Gilet"),
        ("vests", "Vest"), ("coats", "Coat"), ("wraps", "Face Wrap"),
        ("aprons", "Apron"), ("bagstraps", "Bag Strap"),
        ("armortorso", "Body Armor"), ("armorleg", "Leg Armor"),
        ("armorarm", "Arm Armor"), ("armorloadout", "Armor Loadout"),
    ]
}

PLURAL = {
    "Watch": "Watches", "Accessory": "Accessories", "Hair": "Hair",
    "Neckwear": "Neckwear", "Jewellery": "Jewellery", "Vintage Eyewear": "Vintage Eyewear",
    "Dress": "Dresses", "Coveralls": "Coveralls", "Swimsuit": "Swimsuits",
    "Lingerie": "Lingerie", "Gilet": "Gilets", "Vest": "Vests", "Coat": "Coats",
    "Face Wrap": "Face Wraps", "Apron": "Aprons", "Bag Strap": "Bag Straps",
    "Body Armor": "Body Armor", "Leg Armor": "Leg Armor", "Arm Armor": "Arm Armor",
    "Armor Loadout": "Armor Loadouts", "Costume": "Costumes",
}


def plural(label):
    return PLURAL.get(label, label if label.endswith("s") else label + "s")


# Official catalog paths (catalog_shop_sp tree + 5d9e90b6... text table) are
# used when they provide a concrete sub-category.  These are the buckets that
# are not specific enough to replace the kit sub-category fallback.
GENERIC_PATH_LABELS = {
    "Clothing", "Wardrobe", "Electronics Shop", "Barber", "Hair & Makeup",
    "Dress", "Casual", "Hawaiian", "Bomber", "Work", "Accessories", "Tops", "Bottoms", "Footwear", "Headwear", "Eyewear", "Jewelry",
}

MODIFIER_ONLY = {
    "Cargo", "Denim", "Suit", "Sports", "Leather", "Mini", "Souvenir",
    "In-Ear", "Over-Ear", "Standard", "Signature", "Special",
}

# Natural singular/plural display forms of official catalog labels.
DISPLAY_LABELS = {
    "T-Shirts": "T-Shirt", "Basic T-Shirts": "T-Shirt", "Vintage T-Shirts": "T-Shirt",
    "Consignment T-Shirts": "T-Shirt", "Shirts": "Shirt", "Casual Shirts": "Shirt",
    "Dress Shirts": "Shirt", "Patterned Short Sleeve Shirts": "Shirt",
    "Basic Hoodies": "Hoodie", "Cropped Lounge Hoodies": "Hoodie",
    "Basic Sweatshirts": "Sweatshirt", "Vintage Sweatshirts": "Sweatshirt",
    "Leather Jackets": "Jacket", "Denim Jackets": "Jacket", "Suit Jackets": "Jacket",
    "Jackets": "Jacket", "Vintage Leather Boots": "Boots", "Basic Sports Bras": "Sports Bra",
    "Long Sleeve Tops": "Long Sleeve Top",
    "Tank Tops": "Tank Top",
    "Crop Tops": "Crop Top",
    "Halter Neck Tops": "Halter Neck Top",
    "Baseball Caps": "Baseball Cap",
    "Flat Brim Caps": "Flat Brim Cap",
    "Souvenir Baseball Caps": "Souvenir Baseball Cap",
    "Hats": "Hat",
    "Skirts": "Skirt",
    "Mini Skirts": "Mini Skirt",
}

# ---------------------------------------------------------------------------
# catalog_sp clothing (the complete SP clothing item catalog)
# ---------------------------------------------------------------------------

CLOTHING_CLASS = 0xC2286F01
COSMETIC_CLASS = 0xB9B40A57
TAG_MALE = 0xBA83522E
TAG_FEMALE = 0x207EC4AF

# Catalog item type -> (Look kind index, sub page label).
CATALOG_TYPE_KIND = {
    0xE1452659: (1, "T-Shirts & Tops"),
    0x290B0496: (1, "Shirts"),
    0xDBA10E76: (1, "Sweatshirts"),
    0x5E5F46BD: (1, "Hoodies"),
    0x6F58734F: (1, "Jackets"),
    0x341EAB3C: (1, "Bras & Bikini Tops"),
    0x53215604: (2, "Pants"),
    0x192CC69E: (2, "Shorts"),
    0x782A5093: (2, "Skirts"),
    0xD6D02F82: (2, "Leggings"),
    0xF49EA382: (2, "Bikini Bottoms & Leggings"),
    0xCE9D7306: (3, "Footwear"),
    0x851EBBD3: (5, "Hats & Caps"),
    0x47D7C9DA: (5, "Helmets"),
    0x3D13303B: (6, "Glasses"),
    0x9989398B: (7, "Gloves"),
    0x9D0E96C2: (8, "Bags"),
    0xD6F7C02E: (9, "Necklaces"),
    0x4A82D6BD: (9, "Watches"),
    0x2FC8935F: (9, "Bracelets"),
    0x1385E609: (9, "Rings"),
    0x0C1E65EE: (9, "Piercings & Earrings"),
    0x04D4C7F4: (10, "Masks"),
    0xEB0A5F65: (11, "Socks"),
    0x983D1002: (13, "Dresses & Jumpsuits"),
    0xCBD6DCE3: (14, "Coveralls & Unitards"),
    0x918A2899: (15, "Swimsuits & Bodysuits"),
    0x74F87004: (16, "Vests & Gilets"),
    0x1D2C5001: (17, "Body Armor"),
    0x84C9A47F: (18, "Headphones & Earbuds"),
}

# Excluded catalog clothing types (documented in research/CLOTHING_COVERAGE_V16.md):
#   0x857A36BB Outfits & Uniforms (18 untagged preset/whole-look pseudo items)
#   0xEF6BCA4D base body items ("Male"/"Female", 2 untagged)
#   0x08FF18F5 unnamed placeholder items (2 untagged)
CATALOG_EXCLUDED_TYPES = {
    0x857A36BB: "outfit/base-look presets, not single garments",
    0xEF6BCA4D: "base body items (Male/Female)",
    0x08FF18F5: "unnamed placeholder items",
}

# Representative MetaPed category for a catalog type when the kit table has no
# usable category (missing/zero/non-settings helper category).
CATALOG_TYPE_FALLBACK_CAT = {
    0xE1452659: 0xB7174333,  # tshirts
    0x290B0496: 0x1B3E549C,  # shirts
    0xDBA10E76: 0x690FFEE0,  # sweatshirts
    0x5E5F46BD: 0x70D4BE6A,  # hoodies
    0x6F58734F: 0xB82D0DBA,  # jackets
    0x341EAB3C: 0xA997270C,  # bras
    0x53215604: 0x1D4C528A,  # pants
    0x192CC69E: 0x917311A8,  # shorts
    0x782A5093: 0xA0E3AB7F,  # skirts
    0xD6D02F82: 0x1D4C528A,  # pants
    0xF49EA382: 0x768BC00A,  # undies
    0xCE9D7306: 0xD7C6BADD,  # shoes
    0x851EBBD3: 0x9925C067,  # hats
    0x47D7C9DA: 0x119F1244,  # helmets
    0x3D13303B: 0xD49A5421,  # shades
    0x9989398B: 0xEABE0032,  # gloves
    0x9D0E96C2: 0x6BC93976,  # bags
    0xD6F7C02E: 0x284F1925,  # necklaces
    0x4A82D6BD: 0x7FE84E9E,  # watches
    0x2FC8935F: 0xE42FA6F7,  # bracelets
    0x1385E609: 0x7939AA29,  # rings
    0x0C1E65EE: 0x1B2AE76C,  # piercings
    0x04D4C7F4: 0x7505EF42,  # masks
    0xEB0A5F65: 0x7B420F92,  # socks
    0x983D1002: 0xE067789F,  # dress
    0xCBD6DCE3: 0xAC82AD6B,  # fullbody
    0x918A2899: 0x1FA32872,  # swimsuit
    0x74F87004: 0xAC641C9A,  # gilets
    0x1D2C5001: 0xF8BB65BE,  # armortorso
    0x84C9A47F: 0xBCC9A791,  # headphones
}

PSIN_BLOCK_16_OFFSET = 0x2C6190


def read_zkit_rows(path, start, end):
    data = open(path, "rb").read()
    rows = []
    for off in range(start, end + 1, 0x58):
        fields = struct.unpack_from("<12I", data, off)
        asset, fallback, cat = fields[0], fields[1], fields[6]
        if asset == 0:
            continue
        rows.append((asset, fallback, cat))
    return rows


def load_kit_assets(path):
    """Assets that have a parsed kit definition in character_kits_streamed.zmt."""
    text = open(path, encoding="utf-8", errors="ignore").read()
    assets = set()
    for block in text.split('<Item type="_0xF795E8BA">')[1:]:
        m = re.search(r"<_0x65121749>0x([0-9A-Fa-f]+)</_0x65121749>", block)
        if m:
            assets.add(int(m.group(1), 16))
    return assets


# Default kit/pack state hash (joaat("Base")).  A kit definition's records
# carry record pack hashes; catalog_sp child items without records inherit their
# parent definition's records/states (e.g. 0x01338471 -> 0x965AF59D).
BASE_PACK = 0x44E21C90


def load_kit_record_packs(path):
    """Item id -> (parent id, [record pack hashes]) from character_kits_streamed.zmt."""
    root = ET.parse(path).getroot()
    section = root.find("_0x05269A03")
    if section is None:
        raise SystemExit("character_kits_streamed XML has no _0x05269A03 section")
    out = {}
    for group in section.findall("Item"):
        inner = group.find("_0x593BC9C3")
        if inner is None:
            continue
        for item in inner.findall("Item"):
            if item.get("type") != "_0xF795E8BA":
                continue
            item_id = le_hex(item.findtext("_0x65121749"))
            if item_id is None:
                continue
            parent = le_hex(item.findtext("_0x080EEC39")) or 0
            packs = []
            records = item.find("_0xEBACF18C")
            if records is not None:
                for record in records.findall("Item"):
                    pack = record.findtext("_0x3EADDCD7")
                    if pack == "Base":
                        state = BASE_PACK
                    else:
                        state = le_hex(pack) if pack else None
                    if state:
                        packs.append(state)
            out[item_id] = (parent, packs)
    return out


def resolve_kit_record_packs(kit_defs, item_id):
    """First definition record pack list on the item or its parent chain."""
    seen = set()
    cur = item_id
    while cur and cur not in seen and len(seen) < 32:
        seen.add(cur)
        entry = kit_defs.get(cur)
        if entry is None:
            return None
        parent, packs = entry
        if packs:
            return packs
        cur = parent
    return None


def resolve_kit_state(kit_defs, item_id):
    """A valid equip state (prefer Base/default pack) from the kit definition chain."""
    packs = resolve_kit_record_packs(kit_defs, item_id)
    if not packs:
        return None
    return BASE_PACK if BASE_PACK in packs else packs[0]


def select_list(rows, cat_hashes, kit_assets):
    families = collections.defaultdict(list)
    for asset, fallback, cat in rows:
        if cat not in cat_hashes:
            continue
        parent = fallback if fallback else asset
        families[parent].append((asset, fallback, cat))
    out = []
    for family in families.values():
        children = sorted((x for x in family if x[1] != 0), key=lambda x: x[0])
        pick = children[0] if children else sorted(family, key=lambda x: x[0])[0]
        if pick[0] not in kit_assets:
            continue
        out.append((pick[0], pick[2]))
    out.sort(key=lambda x: x[0])
    return out


def le_hex(text):
    if not text:
        return None
    text = text.strip()
    if text.startswith("0x"):
        try:
            return int(text, 16)
        except ValueError:
            return None
    try:
        return int.from_bytes(bytes.fromhex(text), "little")
    except ValueError:
        return None


xml_hash = le_hex


def clean_text(text):
    if not text:
        return None
    text = re.sub(r"~case_lower~([^~]*)~case_end~", lambda m: m.group(1).lower(), text)
    text = re.sub(r"~case_upper~([^~]*)~case_end~", lambda m: m.group(1).upper(), text)
    text = re.sub(r"~[^~]*~", "", text)
    text = " ".join(text.split())
    return text or None


def load_text_table(path):
    raw = json.load(open(path, encoding="utf-8"))
    out = {}
    for key, value in raw.items():
        if isinstance(key, str) and key.lower().startswith("0x") and isinstance(value, str):
            cleaned = clean_text(value)
            if cleaned:
                out[int(key, 16)] = cleaned
    return out


def load_language_dirs(dirs):
    """Merge .zldbmt.json tables; earlier directories (base game) win."""
    out = {}
    for directory in dirs:
        if not directory:
            continue
        for root, _, files in os.walk(directory):
            for name in sorted(files):
                if not name.endswith(".zldbmt.json"):
                    continue
                try:
                    raw = json.load(open(os.path.join(root, name), encoding="utf-8"))
                except Exception:
                    continue
                for key, value in raw.items():
                    if isinstance(key, str) and key.lower().startswith("0x") and isinstance(value, str):
                        cleaned = clean_text(value)
                        if cleaned:
                            h = int(key, 16)
                            if h not in out:
                                out[h] = cleaned
    return out


def phrase_from_path(labels):
    labels = [x for x in labels if x]
    if not labels:
        return None
    root = labels[0]
    tail = labels[1:]
    if root in ("Clothing", "Electronics Shop"):
        if not tail:
            return None
        return tail[-1]
    if root in ("Barber", "Hair & Makeup"):
        if not tail:
            return None
        mods = [x for x in tail if x != "Hairstyle"]
        if mods:
            return f"{mods[-1]} Hairstyle"
        return "Hairstyle" if "Hairstyle" in tail else tail[-1]
    if root == "Wardrobe":
        if not tail:
            return None
        last = tail[-1]
        if last in MODIFIER_ONLY and len(tail) >= 2:
            prev = tail[-2]
            if last == "Mini" and prev == "Skirts":
                return "Mini Skirts"
            if last == "Souvenir" and prev == "Baseball Caps":
                return "Souvenir Baseball Caps"
            if last in ("In-Ear", "Over-Ear") and prev == "Headphones":
                return f"{last} Headphones"
            if prev == "Pants" and last in ("Cargo", "Suit", "Sports", "Leather"):
                return f"{last} Pants"
            if prev == "Shorts" and last in ("Cargo", "Denim"):
                return f"{last} Shorts"
            return f"{last} {prev}"
        return last
    return tail[-1] if tail else None


def load_official_phrases(shop_xml, text_table, wanted_ids):
    root = ET.parse(shop_xml).getroot()
    section = root.find("_0x21102E94")
    if section is None:
        raise SystemExit("catalog_shop_sp XML has no _0x21102E94 shop-tree section")
    paths = collections.defaultdict(list)

    def walk(node, path):
        if node.tag == "Item" and node.get("type") == "_0x89140876":
            key = le_hex(node.findtext("kEY"))
            path = path + [(key, text_table.get(key))]
        children = node.find("_0x60744126")
        if children is not None:
            for child in children.findall("Item"):
                walk(child, path)
        leaves = node.find("_0x4DF9D633")
        if leaves is not None:
            for leaf in leaves.findall("Item"):
                item_id = le_hex(leaf.findtext("kEY"))
                if item_id in wanted_ids:
                    paths[item_id].append(path)
        return paths

    for shop_root in section.findall("Item"):
        children = shop_root.find("_0x60744126")
        if children is not None:
            for child in children.findall("Item"):
                walk(child, [])

    phrases = {}
    for item_id, item_paths in paths.items():
        candidates = set()
        for path in item_paths:
            labels = [label for _, label in path]
            raw = phrase_from_path(labels)
            if not raw or raw in GENERIC_PATH_LABELS:
                continue
            candidates.add(DISPLAY_LABELS.get(raw, raw))
        if candidates:
            phrases[item_id] = sorted(
                candidates, key=lambda s: (-len(s.split()), -len(s), s)
            )[0]
    return phrases


def classify(item_id, cat, generic, official, families):
    if item_id in official:
        return official[item_id], "shop"
    if item_id in families:
        label, sibling = families[item_id]
        return label, f"family:{sibling:08X}"
    if cat in SLOTS:
        key, label = SLOTS[cat]
        if label != generic:
            return label, "slot:" + key
    return generic, ""


def parse_settings_categories(path):
    root = ET.parse(path).getroot()
    section = root.find("_0x6EBBB1F6")
    if section is None:
        raise SystemExit("settings.zmt XML has no _0x6EBBB1F6 category table")
    out = set()
    for item in section.findall("Item"):
        h = le_hex(item.findtext("_0x6098A50E"))
        if h is not None:
            out.add(h)
    return out


def parse_zmt_categories(path):
    """item id -> MetaPed category hash from character_kits_streamed.zmt."""
    root = ET.parse(path).getroot()
    out = {}
    section = root.find("_0x05269A03")
    if section is None:
        return out
    for group in section.findall("Item"):
        inner = group.find("_0x593BC9C3")
        if inner is None:
            continue
        for d in inner.findall("Item"):
            if d.get("type") != "_0xF795E8BA":
                continue
            item_id = le_hex(d.findtext("_0x65121749"))
            cat = le_hex(d.findtext("_0xB53667BE"))
            if item_id is not None and cat is not None:
                out[item_id] = cat
    return out


def parse_catalog_sp(xml_path, raw_path, texts):
    """Return clothing/cosmetic item records with resolved English labels."""
    raw = open(raw_path, "rb").read()
    root = ET.parse(xml_path).getroot()

    labels = {}
    labels_section = root.find("_0x50B297C8")
    if labels_section is not None:
        for wrapper in labels_section.findall("Item"):
            it = wrapper.find("_0x063FA3F2")
            if it is None:
                continue
            item_id = le_hex(it.findtext("kEY"))
            if item_id is None:
                continue
            by_type = {}
            rows = it.find("_0xC9B8217D")
            if rows is not None:
                for row in rows.findall("Item"):
                    rtype = le_hex(row.findtext("type"))
                    raw_ptr = row.findtext("_0x33429E55")
                    if rtype is None or not raw_ptr:
                        continue
                    ptr = int.from_bytes(bytes.fromhex(raw_ptr.strip())[:8], "little")
                    if (ptr & 0x3FFFFF) != 16:
                        continue
                    off = PSIN_BLOCK_16_OFFSET + 4 * (ptr >> 22)
                    if off + 4 <= len(raw):
                        (text_key,) = struct.unpack_from("<I", raw, off)
                        if text_key in texts:
                            by_type[rtype] = texts[text_key]
            labels[item_id] = by_type

    items = {}
    item_section = root.find("_0x0622EDA3")
    if item_section is None:
        raise SystemExit("catalog_sp XML has no _0x0622EDA3 item section")
    for wrapper in item_section.find("_0xC53812FF").findall("Item"):
        it = wrapper.find("_0x063FA3F2")
        if it is None:
            continue
        item_id = le_hex(it.findtext("kEY"))
        cls = le_hex(it.findtext("Group"))
        item_type = le_hex(it.findtext("_0x7A5C560D"))
        if item_id is None or item_type is None:
            continue
        tags = []
        tg = it.find("_0xF964BFB7")
        if tg is not None:
            for row in tg.findall("Item"):
                key = le_hex(row.findtext("kEY"))
                if key is not None:
                    tags.append(key)
        lab = labels.get(item_id, {})
        # Prefer the display-name row (1E32A1BB), then the garment row (00DCA6E6),
        # matching the existing clothing_names resolver.
        name = lab.get(0x1E32A1BB) or lab.get(0x00DCA6E6)
        variant = lab.get(0x73186832)
        items[item_id] = {
            "id": item_id,
            "cls": cls,
            "type": item_type,
            "tags": set(tags),
            "name": name,
            "variant": variant,
        }
    return items


def build_header(shop_matched, unique_ids, stats):
    lines = [
        "//! Generated clothing catalog for Player > Look (Task 63d + v16). DO NOT EDIT BY HAND;",
        "//! regenerate with `python src/tabs/player/clothing_data_gen.py` from extracted game RPFs.",
        "//!",
        "//! Read-only source extracts and one-time vicerpf v0.3.4 commands (outputs outside repo):",
        "//!   vicerpf --names names.txt convert \"G:\\GTA VI\\packs.rpf/packs/base/data/character_kits_streamed.zmt\" -o <out>",
        "//!   vicerpf --names names.txt extract \"G:\\GTA VI\\packs.rpf/packs/base/data/character_kits_streamed.rpf/player_story000_00.zkit\" -o <out>",
        "//!   vicerpf --names names.txt extract \"G:\\GTA VI\\packs.rpf/packs/base/data/character_kits_streamed.rpf/player_story000_01.zkit\" -o <out>",
        "//!   vicerpf --names names.txt convert \"G:\\GTA VI\\pack\\story000\\story000.rpf/data/itemdatabase/catalog_shop_sp.rpf/catalog_shop_sp.zmt\" -o <out>",
        "//!   vicerpf --names names.txt convert \"G:\\GTA VI\\pack\\story000\\story000.rpf/data/itemdatabase/catalog_sp.rpf/catalog_sp.zmt\" -o <out>",
        "//!   vicerpf --names names.txt convert \"G:\\GTA VI\\packs.rpf/packs/base/data/settings.zmt\" -o <out>",
        "//!   vicerpf --names names.txt convert \"G:\\GTA VI\\data.rpf/data/lang/american_final.rpf\" -o <out>",
        "//!   vicerpf --names names.txt convert \"G:\\GTA VI\\pack\\story000\\story000.rpf/data/lang/american_story000.rpf/4c1f373f979f756c.rpf\" -o <out>",
        "//!   vicerpf --names names.txt convert \"G:\\GTA VI\\data.rpf/data/lang/american_final.rpf/5d9e90b6d1695111.zldbmt\" -o <out>",
        "//! Then run the generator with --zkit-00, --zkit-01, --kits-xml, --settings-xml, --shop-xml,",
        "//! --text-json, --catalog-xml, --catalog-raw, --lang-final-dir, --lang-story-dir, --out and --names-out.",
        "//!",
        "//! Sources:",
        "//!   * The original 12 Look types come from the player_story000_00 (Lucia, 1291 records) and",
        "//!     player_story000_01 (Jason, 1130 records) .zkit record tables (0x58-byte kit records at",
        "//!     0x7a5f0 and 0x9c510; +0x00 item id, +0x04 parent/fallback, +0x18 kit category hash).",
        "//!   * v16 adds the complete catalog_sp clothing set (class 0xC2286F01, gender tag",
        "//!     0xBA83522E = Jason / 0x207EC4AF = Lucia) for every clothing type the game sells or",
        "//!     grants (Tops, Bottoms, Shoes, Hats, Glasses, Gloves, Bags, Jewellery, Masks, Socks,",
        "//!     Dresses, Coveralls, Swimsuits, Vests & Gilets, Body Armor, Headphones), plus the",
        "//!     remaining clothing kit categories in the Lucia/Jason .zkit files (dresses, fullbody,",
        "//!     swimsuits, lingerie, gilets, body armor, face wraps, aprons, bag straps, headphones).",
        "//!   * Item category hashes are validated against the 241-entry MetaPed category table in",
        "//!     settings.zmt; each catalog item type maps to its representative MetaPed category",
        "//!     (e.g. Hats & Caps/bandana headwear -> hats, Masks -> masks) and the player .zkit",
        "//!     rows keep their shipped kit category. Only new .zkit rows that have a verified",
        "//!     equip plan in the character kit pair list are added; duplicate equip targets are",
        "//!     skipped.",
        "//!   * catalog_sp item display names resolve through _0x50B297C8/_0xC9B8217D pointers into",
        "//!     catalog_sp.zmt PSIN block 16 (+0x2c6190) and the English text tables; unnamed",
        "//!     garment items get numbered fallback labels.",
        "//!   * catalog_sp rows are kept only when the item or its parent chain resolves to a",
        "//!     kit-definition record pack state (NAT_EQUIP_KIT needs a valid state hash; state",
        "//!     0 is rejected by the game). Rows without a usable definition chain are excluded.",
        f"//!   * {stats['catalog_unusable']} catalog rows were excluded for having no kit-definition",
        "//!     record/pack state to equip.",
        f"//!   * {shop_matched}/{unique_ids} unique generated items have an official shop-tree label;",
        f"//!     {stats['catalog_named']}/{stats['catalog_items']} catalog rows have a resolved English",
        "//!     display name in clothing_names.rs. Labels are numbered stably per character and",
        "//!     sub-category; the stable hex id stays in the data.",
        "",
    ]
    return lines


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--zkit-00", required=True)
    ap.add_argument("--zkit-01", required=True)
    ap.add_argument("--kits-xml", required=True)
    ap.add_argument("--settings-xml", required=True)
    ap.add_argument("--shop-xml", required=True)
    ap.add_argument("--text-json", required=True)
    ap.add_argument("--catalog-xml", required=True)
    ap.add_argument("--catalog-raw", required=True)
    ap.add_argument("--lang-final-dir", required=True)
    ap.add_argument("--lang-story-dir", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--names-out", required=False)
    args = ap.parse_args()

    kit_assets = load_kit_assets(args.kits_xml)
    kit_defs = load_kit_record_packs(args.kits_xml)
    settings_cats = parse_settings_categories(args.settings_xml)
    zkits = {}
    zkit_paths = {"00": args.zkit_00, "01": args.zkit_01}
    for suffix, _, start, end, char_hash in CHARACTERS:
        zkits[char_hash] = read_zkit_rows(zkit_paths[suffix], start, end)

    # Original official labels/families over all zkit rows (unchanged logic).
    all_ids = {i for rows in zkits.values() for i, _, _ in rows}
    text_table = load_text_table(args.text_json)
    official = load_official_phrases(args.shop_xml, text_table, all_ids)
    families = {}
    for rows in zkits.values():
        groups = collections.defaultdict(list)
        for i, base, cat in rows:
            groups[cat, base or i].append(i)
        for ids in groups.values():
            evidence = {official[i]: i for i in ids if i in official}
            if len(evidence) == 1:
                for i in ids:
                    families[i] = next(iter(evidence.items()))

    # Original 12 kinds: select exactly as before so existing ids/order/names stay stable.
    old_selected = {}
    old_ids_by_char = {}
    for suffix, who, _, _, char_hash in CHARACTERS:
        old_selected[char_hash] = {}
        for kind, const, generic, cat_hashes in OLD_KINDS:
            old_selected[char_hash][(kind, const)] = select_list(
                zkits[char_hash], set(cat_hashes), kit_assets
            )
        old_ids_by_char[char_hash] = {
            item_id
            for rows in old_selected[char_hash].values()
            for item_id, _ in rows
        }

    # Pair scan for the player .zkit files (same alignment kit_plans.py uses).
    zkit_pair_info = {}
    for suffix, who, start, end, char_hash in CHARACTERS:
        data = open(zkit_paths[suffix], "rb").read()
        rs = {}
        for off in range(start, end + 1, 0x58):
            fields = struct.unpack_from("<12I", data, off)
            rs[fields[0]] = fields
        pairs = collections.defaultdict(list)
        for off in range(end + 88, len(data) - 7, 4):
            i, s = struct.unpack_from("<II", data, off)
            if i in rs:
                pairs[i].append(s)
        zkit_pair_info[char_hash] = (rs, pairs)

    # Extra zkit rows for new kinds and extra categories in existing kinds.
    excluded_new_zkit = []
    extra_selected = {}
    for suffix, who, _, _, char_hash in CHARACTERS:
        extra_selected[char_hash] = {}
        for kind, const, main_label, generic, cats in NEW_KINDS:
            extra_selected[char_hash][kind] = select_list(
                zkits[char_hash], set(cats), kit_assets
            )
        for kind, cats in EXTRA_KIND_CATS.items():
            const_for_kind = next(c for k, c, _, _, _ in KINDS if k == kind)
            old_ids = {
                i for i, _ in old_selected[char_hash][(kind, const_for_kind)]
            }
            picked = select_list(zkits[char_hash], set(cats), kit_assets)
            extra_selected[char_hash][kind] = [
                (i, c) for i, c in picked if i not in old_ids
            ]

        def supported_new_kit(item_id):
            rs, pairs = zkit_pair_info[char_hash]
            if item_id not in rs:
                return False
            if item_id in pairs:
                return True
            return any(rs[j][1] == item_id and rs[j][6] == rs[item_id][6] for j in pairs)

        for kind, rows in extra_selected[char_hash].items():
            for i, _ in rows:
                if not supported_new_kit(i):
                    excluded_new_zkit.append((char_hash, kind, i, "no player kit pair reference"))
        extra_selected[char_hash] = {
            kind: [(i, c) for i, c in sorted(rows) if supported_new_kit(i)]
            for kind, rows in extra_selected[char_hash].items()
        }

    # Resolve the equipped target of every selected zkit item (old + new) and
    # drop new rows that would duplicate another menu row's equipped target.
    zkit_targets = {}
    zkit_target_ids = {}
    kept_extra_ids = {}
    for suffix, who, _, _, char_hash in CHARACTERS:
        rs, pairs = zkit_pair_info[char_hash]
        old_listed = old_ids_by_char[char_hash]
        raw_extra = {
            i for rows in extra_selected[char_hash].values() for i, _ in rows
        }
        all_listed = old_listed | raw_extra

        def plan_target(i):
            if i in pairs:
                return i
            choices = [j for j in pairs if rs[j][1] == i and rs[j][6] == rs[i][6]]
            if choices:
                j = min(choices, key=lambda j: (j in all_listed, -len(pairs[j]), j))
                return i if j in all_listed else j
            return None

        owner = {}
        for i in sorted(old_listed):
            j = plan_target(i)
            if j is not None:
                if j in owner and owner[j] != i:
                    raise AssertionError(
                        f"old plan target collision {hex(j)}: {hex(owner[j])} vs {hex(i)}"
                    )
                owner[j] = i
        kept = set(old_listed)
        for i in sorted(raw_extra):
            j = plan_target(i)
            if j is None:
                continue
            if j in owner and owner[j] != i:
                for kind in extra_selected[char_hash]:
                    if any(x == i for x, _ in extra_selected[char_hash][kind]):
                        excluded_new_zkit.append(
                            (char_hash, kind, i, f"same equip target as 0x{owner[j]:08X}")
                        )
                continue
            if j not in owner:
                owner[j] = i
            kept.add(i)
        kept_extra_ids[char_hash] = kept
        extra_selected[char_hash] = {
            kind: [(i, c) for i, c in rows if i in kept_extra_ids[char_hash]]
            for kind, rows in extra_selected[char_hash].items()
        }
        zkit_targets[char_hash] = owner
        zkit_target_ids[char_hash] = set(owner)
    zkit_ids_by_char = {}
    for suffix, who, _, _, char_hash in CHARACTERS:
        ids = set(old_ids_by_char[char_hash])
        for rows in extra_selected[char_hash].values():
            ids.update(i for i, _ in rows)
        zkit_ids_by_char[char_hash] = ids

    # Catalog_sp clothing items, names and categories.
    texts = load_language_dirs([args.lang_final_dir, args.lang_story_dir])
    catalog = parse_catalog_sp(args.catalog_xml, args.catalog_raw, texts)
    catalog_type_row = {}
    catalog_rows = collections.defaultdict(list)  # char_hash -> list of row dicts
    catalog_excluded = collections.Counter()
    catalog_skipped_zkit = 0
    catalog_skipped_target = 0
    catalog_untagged = []
    catalog_unusable = []
    for item_id, rec in catalog.items():
        if rec["cls"] != CLOTHING_CLASS:
            continue
        typ = rec["type"]
        if typ in CATALOG_EXCLUDED_TYPES:
            catalog_excluded[typ] += 1
            continue
        if typ not in CATALOG_TYPE_KIND:
            catalog_excluded[typ] += 1
            continue
        tags = rec["tags"]
        male = TAG_MALE in tags
        female = TAG_FEMALE in tags
        if male == female:
            catalog_untagged.append(item_id)
            continue
        kind, sub = CATALOG_TYPE_KIND[typ]
        cat = CATALOG_TYPE_FALLBACK_CAT[typ]
        assert cat in settings_cats, hex(cat)
        for char_hash in ([0x072B3FF4] if male else [0xD058819F]):
            if item_id in zkit_ids_by_char[char_hash]:
                catalog_skipped_zkit += 1
                continue  # already selected from the character .zkit
            if item_id in zkit_target_ids[char_hash]:
                catalog_skipped_target += 1
                continue  # already reachable through a .zkit variant/family plan
            if resolve_kit_state(kit_defs, item_id) is None:
                catalog_unusable.append((char_hash, item_id, rec["name"] or ""))
                continue  # no kit definition record/pack state to equip
            catalog_rows[char_hash].append({
                "id": item_id,
                "kind": kind,
                "sub": sub,
                "category": cat,
                "source": "catalog",
                "official_name": rec["name"],
                "variant": rec["variant"],
            })
    for char_hash in catalog_rows:
        catalog_rows[char_hash].sort(key=lambda r: r["id"])

    # ------------------------------------------------------------------
    # Assemble final per-kind rows.
    # ------------------------------------------------------------------
    # row = {id, name, category, sub, source}
    final_rows = {char_hash: collections.defaultdict(list) for _, _, _, _, char_hash in CHARACTERS}
    labels_old = {}
    for char_hash in final_rows:
        for kind, const, main_label, generic, _ in KINDS:
            if kind not in [k for k, _, _, _ in OLD_KINDS]:
                continue
            old_rows = old_selected[char_hash][(kind, const)]
            for item_id, cat in old_rows:
                label, source = classify(item_id, cat, generic, official, families)
                labels_old[char_hash, kind, item_id] = (label, source)

    # Stable numbering for old rows, exact previous scheme (per character and label, sorted ids).
    char_names_old = {}
    for _, who, _, _, char_hash in CHARACTERS:
        by_label = collections.defaultdict(set)
        for (ch, kind, item_id), (label, _) in labels_old.items():
            if ch == char_hash:
                by_label[label].add(item_id)
        char_names_old[char_hash] = {}
        for label, ids in by_label.items():
            for idx, item_id in enumerate(sorted(ids), 1):
                char_names_old[char_hash][(label, item_id)] = f"{label} {idx:02d}"

    # Helper to append extra zkit rows with new fallback names after old numbering.
    def add_zkit_extra(char_hash, kind, main_label, generic, extra_rows):
        existing_names = {row["name"] for rows_ in final_rows[char_hash].values() for row in rows_}
        # next fallback number per label, continuing after old names in this character
        next_num = {}

        def start_for(label):
            if label in next_num:
                return next_num[label]
            pat = re.compile(r"^" + re.escape(label) + r" (\d+)$")
            used = 0
            for rows_ in final_rows[char_hash].values():
                for row in rows_:
                    m = pat.match(row["name"])
                    if m:
                        used = max(used, int(m.group(1)))
            next_num[label] = used + 1
            return used + 1

        for item_id, cat in extra_rows:
            label, source = classify(item_id, cat, generic, official, families)
            sub = plural(label) if source else "Other " + main_label
            n = start_for(label)
            name = f"{label} {n:02d}"
            next_num[label] = n + 1
            existing_names.add(name)
            final_rows[char_hash][kind].append({
                "id": item_id,
                "name": name,
                "category": cat,
                "sub": sub,
                "source": source,
            })

    def append_catalog_rows(char_hash):
        rows_by_kind = collections.defaultdict(list)
        for r in catalog_rows[char_hash]:
            rows_by_kind[r["kind"]].append(r)
        for kind, crows in rows_by_kind.items():
            main_label = [m for k, _, m, _, _ in KINDS if k == kind][0]
            generic = [g for k, _, _, g, _ in KINDS if k == kind][0]
            existing_names = {row["name"] for rows_ in final_rows[char_hash].values() for row in rows_}
            next_num = {}

            def start_for(label):
                if label in next_num:
                    return next_num[label]
                pat = re.compile(r"^" + re.escape(label) + r" (\d+)$")
                used = 0
                for rows_ in final_rows[char_hash].values():
                    for row in rows_:
                        m = pat.match(row["name"])
                        if m:
                            used = max(used, int(m.group(1)))
                next_num[label] = used + 1
                return used + 1

            for r in sorted(crows, key=lambda x: x["id"]):
                name = r["official_name"]
                if not name:
                    n = start_for(generic)
                    name = f"{generic} {n:02d}"
                    next_num[generic] = n + 1
                    while name in existing_names:
                        n = start_for(generic)
                        name = f"{generic} {n:02d}"
                        next_num[generic] = n + 1
                existing_names.add(name)
                final_rows[char_hash][kind].append({
                    "id": r["id"],
                    "name": name,
                    "category": r["category"],
                    "sub": r["sub"],
                    "source": "catalog",
                })

    for _, who, _, _, char_hash in CHARACTERS:
        for kind, const, main_label, generic, _ in KINDS:
            if kind in [k for k, _, _, _ in OLD_KINDS]:
                for item_id, cat in old_selected[char_hash][(kind, const)]:
                    label, source = labels_old[char_hash, kind, item_id]
                    sub = plural(label) if source else "Other " + main_label
                    name = char_names_old[char_hash][(label, item_id)]
                    final_rows[char_hash][kind].append({
                        "id": item_id,
                        "name": name,
                        "category": cat,
                        "sub": sub,
                        "source": source,
                    })
        for kind, _, main_label, generic, _ in KINDS:
            if kind in extra_selected[char_hash]:
                add_zkit_extra(
                    char_hash, kind, main_label, generic,
                    extra_selected[char_hash][kind],
                )
        append_catalog_rows(char_hash)

    # Deduplicate IDs within each kind (old Accessories overlaps dedicated lists only
    # across kinds; duplicates inside a list would be a data bug).
    for char_hash, by_kind in final_rows.items():
        for kind, rows in by_kind.items():
            ids = [r["id"] for r in rows]
            assert len(ids) == len(set(ids)), (hex(char_hash), kind, "duplicate item id in list")

    # ------------------------------------------------------------------
    # Display names (official game names) and deduplication per list.
    # ------------------------------------------------------------------
    def catalog_display(item_id):
        rec = catalog.get(item_id)
        return rec["name"] if rec else None

    # Preserve the existing display names (Task 73 output) for ids that were
    # already in the original 24 lists: dedupe old named rows per old list.
    old_display = {}
    old_display_taken = {}
    for _, who, _, _, char_hash in CHARACTERS:
        for kind, const, generic, _ in OLD_KINDS:
            base_by_id = []
            for item_id, _ in old_selected[char_hash][(kind, const)]:
                base_by_id.append((item_id, catalog_display(item_id)))
            counts = collections.Counter(b for _, b in base_by_id if b)
            seen = collections.Counter()
            for item_id, base in base_by_id:
                if not base:
                    continue
                seen[base] += 1
                final = base if counts[base] == 1 or seen[base] == 1 else f"{base} {seen[base]}"
                if item_id in old_display_taken:
                    assert old_display_taken[item_id] == final, (
                        f"existing display name conflict for 0x{item_id:08X}: "
                        f"{old_display_taken[item_id]!r} vs {final!r}"
                    )
                else:
                    old_display_taken[item_id] = final
                    old_display[item_id] = final

    names_map = dict(old_display)
    for _, who, _, _, char_hash in CHARACTERS:
        used = set()
        # Existing names (official display names and fallback labels) keep their text.
        for r_old in final_rows[char_hash].values():
            for r in r_old:
                if r["id"] in old_display:
                    used.add(old_display[r["id"]])
                elif r["source"] != "catalog":
                    used.add(r["name"])
        for kind, const, main_label, generic, _ in KINDS:
            rows = final_rows[char_hash][kind]
            for r in rows:
                if r["id"] in names_map:
                    continue
                base = catalog_display(r["id"])
                if not base:
                    continue
                final = base
                if final in used:
                    n = 2
                    while f"{base} {n}" in used:
                        n += 1
                    final = f"{base} {n}"
                names_map[r["id"]] = final
                used.add(final)

    # Verify every display name is unique within each (character, kind) list.
    for _, who, _, _, char_hash in CHARACTERS:
        for kind, const, main_label, generic, _ in KINDS:
            displays = [
                names_map.get(r["id"], r["name"])
                for r in final_rows[char_hash][kind]
            ]
            dupes = [x for x, n in collections.Counter(displays).items() if n > 1]
            assert not dupes, (who, main_label, dupes[:5])

    # New catalog rows carry their final display name in KitItem.name as well
    # (existing rows keep their historical fallback labels; clothing_names
    # holds the official override for every named id).
    for char_hash, by_kind in final_rows.items():
        for kind, rows in by_kind.items():
            for r in rows:
                if r["source"] == "catalog" and r["id"] in names_map:
                    r["name"] = names_map[r["id"]]

    # ------------------------------------------------------------------
    # Catalog metadata outputs (kit_category / kit_slots / PAGES)
    # ------------------------------------------------------------------
    expanded_cats = set()
    for kind, const, main_label, generic, cats in KINDS:
        expanded_cats.update(cats)
    for kind, cats in EXTRA_KIND_CATS.items():
        expanded_cats.update(cats)

    kit_categories = {}
    for char_hash, rows in zkits.items():
        for asset, _, cat in rows:
            if cat in expanded_cats:
                kit_categories[asset] = cat
    for char_hash, by_kind in final_rows.items():
        for kind, rows in by_kind.items():
            for r in rows:
                if r["id"] in kit_categories and r["source"] != "catalog":
                    assert kit_categories[r["id"]] == r["category"], (
                        hex(r["id"]), hex(kit_categories[r["id"]]), hex(r["category"])
                    )
                kit_categories[r["id"]] = r["category"]

    # Body-slot coverage from the shipped kit record categories (both
    # characters, all rows, not only the catalog entries). A dress /
    # one-piece occupies the top AND bottom slot.
    SLOT_TOP, SLOT_BOTTOM, SLOT_SHOES, SLOT_HAT = 1, 2, 4, 8
    SLOT_GLASSES, SLOT_GLOVES, SLOT_BAG, SLOT_MASK = 16, 32, 64, 128
    SLOT_SOCKS, SLOT_HAIR = 256, 512
    slot_of = {}
    for cat in OLD_KINDS[0][3]:
        slot_of[cat] = SLOT_TOP
    for cat in OLD_KINDS[1][3]:
        slot_of[cat] = SLOT_BOTTOM
    for cat in OLD_KINDS[2][3]:
        slot_of[cat] = SLOT_SHOES
    for cat in OLD_KINDS[4][3]:
        slot_of[cat] = SLOT_HAT
    for cat in OLD_KINDS[5][3]:
        slot_of[cat] = SLOT_GLASSES
    for cat in OLD_KINDS[6][3]:
        slot_of[cat] = SLOT_GLOVES
    for cat in OLD_KINDS[7][3]:
        slot_of[cat] = SLOT_BAG
    for cat in OLD_KINDS[9][3]:
        slot_of[cat] = SLOT_MASK
    for cat in OLD_KINDS[10][3]:
        slot_of[cat] = SLOT_SOCKS
    for cat in OLD_KINDS[11][3]:
        slot_of[cat] = SLOT_HAIR
    # Shop catalog labels / one-piece families and new v16 categories.
    for cat in (0xE067789F, 0xAC82AD6B, 0x1FA32872, 0x596DBAB8, 0xB26E035D):
        slot_of[cat] = SLOT_TOP | SLOT_BOTTOM
    slot_of[0x4E347DC1] = SLOT_BOTTOM
    for cat in (0xAC641C9A, 0x485EE834, 0xE06D30CE, 0x76F0E272):
        slot_of[cat] = SLOT_TOP
    slot_of[0xBF718B3A] = SLOT_MASK
    slot_of[0x36F78B53] = SLOT_BAG
    # Body armor (armortorso, armorleg, armorarm, armorloadout) uses its own
    # MetaPed category rather than a body coverage bit.
    kit_slots = {}
    for char_hash, rows in zkits.items():
        for asset, _, cat in rows:
            mask = slot_of.get(cat, 0)
            if mask:
                kit_slots[asset] = mask
    for char_hash, by_kind in final_rows.items():
        for kind, rows in by_kind.items():
            for r in rows:
                mask = slot_of.get(r["category"], 0)
                if mask:
                    if r["id"] in kit_slots and r["source"] != "catalog":
                        assert kit_slots[r["id"]] == mask, (
                            hex(r["id"]), kit_slots[r["id"]], mask
                        )
                    kit_slots[r["id"]] = mask

    # Pages: preserve the existing prefix, append new sub pages and new kinds.
    page_list = []
    seen_pages = set()
    for kind, sub in PRESERVED_PAGES:
        page_list.append((kind, sub))
        seen_pages.add((kind, sub))
    groups_by_kind = {}
    for kind, const, main_label, generic, _ in KINDS:
        groups = set()
        for _, _, _, _, char_hash in CHARACTERS:
            rows = final_rows[char_hash][kind]
            if rows:
                groups.update(r["sub"] for r in rows)
        groups_by_kind[kind] = groups
    new_kind_ids = {k for k, _, _, _, _ in NEW_KINDS}
    # New subpages for existing kinds (if the kind already had multiple groups).
    for kind, const, main_label, generic, _ in KINDS:
        if kind in new_kind_ids:
            continue
        if kind == 12:
            # Hair pages are owned by the hair/hairstyle work; the existing
            # placeholder pages stay untouched.
            continue
        groups = groups_by_kind[kind]
        if not any(p[0] == kind and p[1] == "" for p in PRESERVED_PAGES):
            continue
        if len(groups) <= 1:
            continue
        for group in sorted(groups, key=lambda x: (x.startswith("Other "), x)):
            if (kind, group) in seen_pages:
                continue
            page_list.append((kind, group))
            seen_pages.add((kind, group))
    # New kinds: main page then sub pages (unless only a single group).
    for kind, const, main_label, generic, _ in NEW_KINDS:
        if (kind, "") not in seen_pages:
            page_list.append((kind, ""))
            seen_pages.add((kind, ""))
        groups = groups_by_kind[kind]
        if len(groups) > 1:
            for group in sorted(groups, key=lambda x: (x.startswith("Other "), x)):
                if (kind, group) in seen_pages:
                    continue
                page_list.append((kind, group))
                seen_pages.add((kind, group))

    def page_token(main_label, sub):
        token = "Look" + re.sub("[^A-Za-z0-9]", "", main_label) + re.sub(
            "[^A-Za-z0-9]", "", sub
        )
        return token

    tokens = set()
    for kind, sub in page_list:
        main_label = [m for k, _, m, _, _ in KINDS if k == kind][0]
        token = page_token(main_label, sub)
        assert token not in tokens, ("duplicate page token", token)
        tokens.add(token)

    # ------------------------------------------------------------------
    # Stats / write clothing_data.rs
    # ------------------------------------------------------------------
    unique_ids = set()
    total_rows = 0
    for char_hash, by_kind in final_rows.items():
        for kind, rows in by_kind.items():
            total_rows += len(rows)
            unique_ids.update(r["id"] for r in rows)

    catalog_row_count = sum(
        1 for by_kind in final_rows.values() for rows in by_kind.values()
        for r in rows if r["source"] == "catalog"
    )
    catalog_item_count = catalog_rows_total = 0
    for char_hash in final_rows:
        catalog_rows_total += len(catalog_rows[char_hash])
    catalog_named_count = sum(
        1 for by_kind in final_rows.values() for rows in by_kind.values()
        for r in rows if r["source"] == "catalog"
        and catalog.get(r["id"], {}).get("name")
    )
    stats = {
        "catalog_items": catalog_rows_total,
        "catalog_named": catalog_named_count,
        "catalog_unusable": len(catalog_unusable),
    }

    lines = build_header(len(unique_ids.intersection(official)), len(unique_ids), stats)
    lines.append(f"/// Total unique kit IDs across all generated lists.")
    lines.append(f"pub const UNIQUE_IDS: usize = {len(unique_ids)};")
    lines.append(f"/// Total generated list rows (across both characters, before shared accessory duplicates).")
    lines.append(f"pub const TOTAL_ROWS: usize = {total_rows};")
    lines.append(f"/// Catalog_sp clothing rows added by v16: {catalog_row_count}.")
    lines.append(f"pub const CATALOG_ROWS: usize = {catalog_row_count};")
    lines.append("")
    lines.append("#[derive(Clone, Copy, Debug)]")
    lines.append("pub struct KitItem {")
    lines.append("    pub id: u32,")
    lines.append("    pub name: &'static str,")
    lines.append("    pub category: u32,")
    lines.append("    pub sub: &'static str,")
    lines.append("    pub source: &'static str,")
    lines.append("}")
    lines.append("")
    for suffix, who, _, _, char_hash in CHARACTERS:
        for kind, const, main_label, generic, _ in KINDS:
            items = final_rows[char_hash][kind]
            lines.append(f"pub const {who}_{const}: &[KitItem] = &[")
            for r in items:
                name = r["name"].replace("\\", "\\\\").replace('"', '\\"')
                sub = r["sub"].replace("\\", "\\\\").replace('"', '\\"')
                source = r["source"].replace("\\", "\\\\").replace('"', '\\"')
                lines.append(
                    f'    KitItem {{ id: 0x{r["id"]:08X}, name: "{name}", category: 0x{r["category"]:08X}, sub: "{sub}", source: "{source}" }},'
                )
            lines.append("];")
            lines.append("")

    lines.append("/// Returns the generated list for a character hash and ClothingType index (1..=18); empty if none.")
    lines.append("pub fn items(char_hash: u32, kind_idx: usize) -> &'static [KitItem] {")
    lines.append("    match (char_hash, kind_idx) {")
    for _, who, _, _, char_hash in CHARACTERS:
        for kind, const, _, _, _ in KINDS:
            lines.append(f"        (0x{char_hash:08X}, {kind}) => {who}_{const},")
    lines.append("        _ => &[],")
    lines.append("    }")
    lines.append("}")
    lines.append("")

    lines.append("/// Category hash for kit ids in the generated player catalogs (used to replace the worn item in the same slot).")
    lines.append("pub fn kit_category(id: u32) -> Option<u32> {")
    lines.append("    match id {")
    for item_id in sorted(kit_categories):
        lines.append(f"        0x{item_id:08X} => Some(0x{kit_categories[item_id]:08X}),")
    lines.append("        _ => None,")
    lines.append("    }")
    lines.append("}")
    lines.append("")

    lines.append("/// Body-slot coverage bits of a kit from the shipped kit record categories.")
    for name, bit in [
        ("TOP", SLOT_TOP), ("BOTTOM", SLOT_BOTTOM), ("SHOES", SLOT_SHOES),
        ("HAT", SLOT_HAT), ("GLASSES", SLOT_GLASSES), ("GLOVES", SLOT_GLOVES),
        ("BAG", SLOT_BAG), ("MASK", SLOT_MASK), ("SOCKS", SLOT_SOCKS), ("HAIR", SLOT_HAIR),
    ]:
        lines.append(f"pub const SLOT_{name}: u32 = {bit};")
    lines.append("pub fn kit_slots(id: u32) -> u32 {")
    lines.append("    match id {")
    for item_id in sorted(kit_slots):
        lines.append(f"        0x{item_id:08X} => 0x{kit_slots[item_id]:X},")
    lines.append("        _ => 0,")
    lines.append("    }")
    lines.append("}")
    lines.append("")

    lines.append("/// Kind, subcategory (empty for main page), stable favourite token, page definition.")
    lines.append("pub const PAGES: &[(usize, &str, &str, crate::core::tab::PageDef)] = &[")
    for kind, sub in page_list:
        main_label = [m for k, _, m, _, _ in KINDS if k == kind][0]
        token = page_token(main_label, sub)
        title = sub or main_label
        heading = (main_label + " / " + sub if sub else "Look / " + main_label).upper()
        lines.append(
            f'    ({kind}, "{sub}", "{token}", crate::core::tab::PageDef::new("{title}", "{heading}", false)),'
        )
    lines.extend(["];", ""])

    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))

    summary = {
        "unique_ids": len(unique_ids),
        "total_rows": total_rows,
        "catalog_rows": catalog_row_count,
        "catalog_items": catalog_rows_total,
        "catalog_named": catalog_named_count,
        "catalog_excluded_types": {f"{k:08X}": v for k, v in catalog_excluded.items()},
        "catalog_untagged": [f"{i:08X}" for i in catalog_untagged],
        "catalog_unusable": [f"{i:08X}" for _, i, _ in catalog_unusable],
        "category_count": len(seen_pages) and len(page_list),
        "pages": len(page_list),
        "rows": {},
    }
    print(f"wrote {args.out}: {len(lines)} lines, {len(unique_ids)} unique items, "
          f"{total_rows} rows, {len(unique_ids.intersection(official))} with official catalog path labels")
    print(f"catalog rows {catalog_row_count}, named {catalog_named_count}/{catalog_rows_total}, "
          f"excluded {dict(catalog_excluded)}, catalog skipped already in .zkit lists "
          f"{catalog_skipped_zkit}, skipped as .zkit equip targets {catalog_skipped_target}, "
          f"untagged real skipped {len(catalog_untagged)}, "
          f"unusable no kit state {len(catalog_unusable)}")
    for ch, iid, name in catalog_unusable:
        print(f"  catalog unusable char={ch:08X} id=0x{iid:08X} name={name!r}")
    print(f"excluded new .zkit rows: {len(excluded_new_zkit)}")
    for ch, kind, iid, reason in excluded_new_zkit:
        print(f"  {ch:08X} kind={kind} id=0x{iid:08X} {reason}")
    for _, who, _, _, char_hash in CHARACTERS:
        counts = {}
        for kind, const, main_label, _, _ in KINDS:
            rows = final_rows[char_hash][kind]
            counts[const] = len(rows)
            summary["rows"].setdefault(who, {})[const] = len(rows)
        print(who, counts)
    print("pages", len(page_list))

    # ------------------------------------------------------------------
    # Optional clothing_names.rs (official English display names + tests)
    # ------------------------------------------------------------------
    if args.names_out:
        entries = sorted(names_map.items())
        menu_ids = set(unique_ids)
        named_menu = sorted(i for i in menu_ids if i in names_map)
        nl = [
            "//! Generated English display names for player clothing/hair kit IDs (Task 73 + v16).",
            "//! DO NOT EDIT BY HAND; regenerate with `python src/tabs/player/clothing_data_gen.py --names-out ...`.",
            "//!",
            "//! Chain: item id == catalog_sp.zmt (_0x50B297C8/Item/_0x063FA3F2/kEY) ->",
            "//! _0xC9B8217D/Item (type 0x1E32A1BB display name, else 0x00DCA6E6) -> _0x33429E55 PSIN",
            "//! block-16 u32 pointer (raw catalog_sp.zmt + 0x2C6190 + 4 * (ptr >> 22)) -> English text",
            "//! tables (american_final base game + american_story000 story pack).",
            "//!",
            f"//! Named clothes data.rs coverage: {len(named_menu)}/{len(menu_ids)} unique menu IDs.",
            f"//! Total sorted entries: {len(entries)} (catalog_sp clothing display names, deduplicated per list).",
            "",
            "const NAMES: &[(u32, &str)] = &[",
        ]
        for item_id, label in entries:
            esc = label.replace("\\", "\\\\").replace('"', '\\"')
            nl.append(f'    (0x{item_id:08X}, "{esc}"),')
        nl.extend([
            "];",
            "",
            "/// Returns the original English game display name for a clothing or hair kit ID, if available.",
            "pub fn name(id: u32) -> Option<&'static str> {",
            "    NAMES.binary_search_by_key(&id, |&(k, _)| k).ok().map(|i| NAMES[i].1)",
            "}",
            "",
            "#[cfg(test)]",
            "mod tests {",
            "    use super::*;",
            "    use crate::tabs::player::clothing_data;",
            "    use std::collections::BTreeSet;",
            "",
            "    #[test]",
            "    fn table_is_strictly_sorted_and_non_empty() {",
            "        assert!(!NAMES.is_empty());",
            "        for &(id, label) in NAMES {",
            "            assert_ne!(id, 0);",
            '            assert!(!label.is_empty(), "empty name for 0x{id:08X}");',
            '            assert_eq!(label, label.trim(), "untrimmed name for 0x{id:08X}");',
            '            assert!(!label.contains(\'~\'), "raw tag in name for 0x{id:08X}: {label}");',
            "        }",
            "        for w in NAMES.windows(2) {",
            "            assert!(w[0].0 < w[1].0, \"NAMES not strictly sorted: 0x{:08X} >= 0x{:08X}\", w[0].0, w[1].0);",
            "        }",
            "    }",
            "",
            "    #[test]",
            "    fn known_verified_ids_resolve() {",
            '        assert_eq!(name(0x0263CEF9), Some("Classic Biker Jacket"));',
            '        assert_eq!(name(0x051239F9), Some("Worn Casual Shirt"));',
            '        assert_eq!(name(0x0DED0891), Some("Baddie Zipped Hoodie"));',
            '        assert_eq!(name(0x00663C84), Some("Plain Sports Socks"));',
            '        assert_eq!(name(0x08E5805D), Some("VC Narcos Cap"));',
            '        assert_eq!(name(0x1D5CFEE1), Some("VC Narcos Cap 2"));',
            '        assert_eq!(name(0x4C4ECAE2), Some("Layered Flow"));',
            '        assert_eq!(name(0xB82FE78D), Some("Curly High Bun & Center Part"));',
            '        assert_eq!(name(0x62D46413), Some("Slim Pressed Crease Pants"));',
            '        assert_eq!(name(0x7E50CBDD), Some("Relaxed Pressed Crease Pants"));',
            "        assert_eq!(name(0x00000000), None);",
            "    }",
            "",
            "    #[test]",
            "    fn resolved_names_are_unique_within_each_wardrobe_list() {",
            "        let lists: &[(&str, &[clothing_data::KitItem])] = &[",
        ])
        for _, who, _, _, _ in CHARACTERS:
            for kind, const, _, _, _ in KINDS:
                nl.append(f'            ("{who}_{const}", clothing_data::{who}_{const}),')
        nl.extend([
            "        ];",
            "        for &(list_name, items) in lists {",
            "            let mut seen = BTreeSet::new();",
            "            for item in items {",
            "                let display = name(item.id).unwrap_or(item.name);",
            '                assert!(seen.insert(display), "duplicate display name {display:?} in {list_name} (0x{:08X})", item.id);',
            "            }",
            "        }",
            "    }",
            "}",
            "",
        ])
        with open(args.names_out, "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(nl))
        print(f"wrote {args.names_out}: {len(entries)} names, {len(named_menu)}/{len(menu_ids)} menu ids named")


if __name__ == "__main__":
    main()
