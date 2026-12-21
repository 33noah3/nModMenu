// Key, catalog hash, default hide. Keep in sync with ClothingHider.ini.
pub const SWITCHES: &[(&str,u32,bool)] = &[
    // Headwear and jewellery default visible: undressed keeps them on. No Hat /
    // No Glasses are the quick switches for hats/helmets and glasses.
    ("Hats",0x9925c067,false), ("Helmets",0x119f1244,false),
    ("Shades",0xd49a5421,false), ("Goggles",0x7a4cdfc3,false),
    ("Specs",0xaa762282,false), ("Masks",0x7505ef42,true),
    ("Bandanas",0xb8f8d0ae,true), ("Gloves",0xeabe0032,true),
    ("Bags",0x6bc93976,true), ("Backpacks",0xa0d27180,true),
    ("OuterLayer",0xa87ecfc9,true), ("Necklaces",0x284f1925,false),
    ("Neckwear",0x5fc29285,true), ("Watches",0x7fe84e9e,false),
    ("Headphones",0xbcc9a791,false), ("Rings",0x7939aa29,false),
    ("Bracelets",0xe42fa6f7,false), ("Socks",0x7b420f92,true),
    ("Shoes",0xd7c6badd,true),
    ("Pants",0x1d4c528a,true), ("Bras",0xa997270c,true),
    ("UpperShirt",0x640fa6a8,true),
    ("TankTops",0x3f50f104,true), ("Skirts",0xa0e3ab7f,true),
    ("Shorts",0x917311a8,true), ("Undies",0x768bc00a,true),
    ("Piercings",0x1b2ae76c,false),
    ("Anklets",0xc612ee21,false), ("BodyChains",0x30a19102,false),
];

// Categories of the two menu quick switches. Only these, nothing else, and independent
// of `Enabled`: the body path (uncovered/cover_id/exposed/masks/groin stub) stays vanilla.
pub const HAT_CATEGORIES: [u32;2] = [0x9925c067,0x119f1244]; // Hats, Helmets
pub const GLASSES_CATEGORIES: [u32;3] = [0xd49a5421,0x7a4cdfc3,0xaa762282]; // Shades, Goggles, Specs

pub fn name(hash:u32)->&'static str {
    if let Some(&(key,_,_))=SWITCHES.iter().find(|x|x.1==hash) {return key}
    match hash {
        0x864b03ae=>"hair",0x5438003c=>"hairaccs",0x44d2709f=>"beard",
        0xf87ba513=>"eyecaps",0xea24b45e=>"eyes",0x378ad10c=>"heads",
        0x96edae5c=>"teeth",0xb1b19590=>"teethaccs",0x44925bfd=>"bodylowers",
        0x3817131d=>"bodyuppers",0x560bfb65=>"bodynipples",0xa228cc57=>"bodyhair",
        0xc9469a2b=>"toenails",0xb7f3eca1=>"fingernails",0x602915c5=>"hands",
        0x7c50ad43=>"brows",0x83a664e7=>"lashes",0x110a4625=>"bodyupper",
        0xa44995a8=>"face",0x84533f51=>"head",0x43caca9b=>"lower",0x2a7a13a4=>"bodygenitals",
        _=>"unknown"
    }
}

fn extra_allowed(hash:u32)->bool {
    // Reserve unresolved entries that every outfit of a protagonist contains as well.
    !matches!(hash,0|u32::MAX|0xc8bc4e01|0xdc6b933b|0x9d283797|0x36f78b53|0x8c8f5410|0x775184b7|0x904bb7ce) && name(hash)=="unknown"
}

impl Config {
    // Jewelry is off by default and sits on the skin, so it does not need the cut.
    pub fn hides_everything(&self)->bool {
        self.other && self.hide.iter().zip(SWITCHES).all(|(&on,v)|on || !v.2)
    }
    pub fn hides(&self,hash:u32)->bool {
        if let Some(i)=SWITCHES.iter().position(|v|v.1==hash) {return self.hide[i]}
        extra_allowed(hash) && (self.other || self.extra.contains(&hash))
    }
}
