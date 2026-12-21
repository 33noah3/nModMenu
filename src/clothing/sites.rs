const SITE: usize = 0x27a5c41;
const METHOD: usize = 0x2a8970;
const WORD: u64 = 0x8b48fdb02d2ae828;
const STAMP: u32 = 0x6af783d4;
const MIN_GAME_IMAGE_SIZE: u32 = 0xb06d000;
const SELECT_START: usize = 0x2a8970;
const SELECT_LEN: usize = 0x101;
const SELECT_HASH: u64 = 0x13b36f75b745e650;
const DRAW_START: usize = 0x27a5b30;
const DRAW_LEN: usize = 0x700;
const DRAW_HASH: u64 = 0x1641092990d7f57e;
// Secondary component draw path (0x27a63a0, called from 0xac79a0/0xac7740).
// It shares the same component selector 0x2a8970 and cover setter 0x5580080
// but was previously unhooked, so hidden garments still fed this pass
// (secondary/prepass mixing, visible as clothing AO/self-shadow on skin).
const DRAW2_START: usize = 0x27a63a0;
const DRAW2_LEN: usize = 0x4c0;
const DRAW2_HASH: u64 = 0x3c84db6c9b7f489e;
const DRAW2_SITE: usize = 0x27a6443;
const LOOP_START: usize = 0x27a6860;
const LOOP_LEN: usize = 0x446;
const LOOP_HASH: u64 = 0xd3b2e5e63918b8cd;
const HANDLER_START: usize = 0x35b4700;
const HANDLER_LEN: usize = 0x62c;
const HANDLER_HASH: u64 = 0x8adc2cba7c1a27ef;
const COVER_SITE: usize = 0x27a5e5c;
const COVER2_SITE: usize = 0x27a6528;
const COVER_METHOD: usize = 0x5580080;
const COVER_START: usize = 0x5580080;
const COVER_LEN: usize = 0x6b0;
const COVER_HASH: u64 = 0xaf87169a0fc7804a;
const RESOLVE_START: usize = 0x2790c00;
const RESOLVE_LEN: usize = 0x7df;
const RESOLVE_HASH: u64 = 0x844a4ba0c1c0e62;
const OUTFIT_START: usize = 0x2791fa0;
const OUTFIT_LEN: usize = 0x24e4;
const OUTFIT_HASH: u64 = 0x258cf0cc9a2abfe5;
const RESOLVE_SITE: usize = 0x2791fe3;
const RESOLVE_SITE2: usize = 0x2791ff8;
const RESOLVE_METHOD: usize = 0x2790c00;
const UPLOAD_START: usize = 0x3aea70;
const UPLOAD_LEN: usize = 0x344;
const UPLOAD_HASH: u64 = 0x2e4548f61eacd61c;
const BUILD_START: usize = 0x3adf90;
const BUILD_LEN: usize = 0x6ef;
const BUILD_HASH: u64 = 0x11d4b01302b14b5e;
const UPDATE_START: usize = 0x35b3b30;
const UPDATE_LEN: usize = 0xbb8;
const UPDATE_HASH: u64 = 0x44a1366f749c7023;
const STRAND_START: usize = 0x5567fb0;
const STRAND_LEN: usize = 0x19b;
const STRAND_HASH: u64 = 0x64c94a59669cdf18;
const HAIR_START: usize = 0x3b0180;
const HAIR_LEN: usize = 0x13e1;
const HAIR_HASH: u64 = 0x62ad42a90081358d;
const UPLOAD_SITE: usize = 0x3ae300;
const UPLOAD_SITE2: usize = 0x35b3d85;
const UPLOAD_METHOD: usize = 0x3aea70;
const STRAND_SITE: usize = 0x3b13e7;
const STRAND_METHOD: usize = 0x5567fb0;
const TLS_INDEX: usize = 0x6e08b2c;

// Independent ped geometry loop, including its selector argument setup.
const GEOMETRY_START: usize = 0x3266d10;
const GEOMETRY_LEN: usize = 0x176c;
const GEOMETRY_HASH: u64 = 0x0c7ca8c0c0461df9;
const GEOMETRY_SITE: usize = 0x326727a;
