use super::hooks::safe_read;

fn bytes<const N:usize>(addr:usize)->Option<[u8;N]> {
    let mut buf=[0;N];
    (addr>=0x10000 && addr<0x8000_0000_0000 && safe_read(addr,&mut buf)).then_some(buf)
}
pub fn pointer(addr:usize)->Option<usize> {
    let p=usize::from_le_bytes(bytes(addr)?);
    (p>=0x10000 && p<0x8000_0000_0000 && p&7==0).then_some(p)
}
fn u32_at(addr:usize)->Option<u32> {Some(u32::from_le_bytes(bytes(addr)?))}

// The game's IS_PED_HUMAN handler (0x2144d20 -> 0x4ead9e0 -> 0x4ead9f0) reads
// the dword at [[ped+0x20]+0x264] and returns true only for these two values.
pub fn human_kind(kind:u32)->bool { kind==0 || kind==0xf6a70676 }

pub fn is_human_ped(ped:usize)->Option<bool> {
    let component=pointer(ped+0x20)?;
    Some(human_kind(u32_at(component+0x264)?))
}

// 0x4f3ff51 obtains the factory argument stored at owner+8 (0xb7823).
// It is not the ped. Invert the actual assignment at 0x4f40072, the same
// ped+0x28 link used by scan(). Only the worker reads the pool (0x1d81205).
pub const PED_POOL:usize=0xabb6918;

pub fn map_owners(pool:usize,owners:&[usize],mapped:&mut Vec<usize>) {
    map_peds(pool,owners,mapped,&|owner|Some(owner));
}

/// Replaces render data pointers by the render owners of the peds they belong to.
pub fn owners_of_gfx(pool:usize,gfx:&mut Vec<usize>,mapped:&mut Vec<usize>) {
    map_peds(pool,gfx,mapped,&|owner|pointer(owner+0x158));
    gfx.clear();
    gfx.extend(mapped.iter().filter(|&&ped|ped!=0).filter_map(|&ped|pointer(ped+0x28)));
    gfx.sort_unstable();
}

fn map_peds(pool:usize,owners:&[usize],mapped:&mut Vec<usize>,key:&dyn Fn(usize)->Option<usize>) {
    mapped.clear();
    mapped.resize(owners.len(),0);
    if owners.is_empty() || pool==0 {return}
    let Some(storage)=pointer(pool) else {return};
    let Some(stride)=u32_at(pool+8) else {return};
    let Some(count)=u32_at(pool+0xc) else {return};
    let Some(flags)=pointer(pool+0x28) else {return};
    let Some(mask)=u32_at(pool+0x30) else {return};
    if !(0xa0..=0x10000).contains(&stride) || stride%8!=0 ||
       !(1..=0x10000).contains(&count) || mask==0 {return}

    // 0x31343e..0x3134a5 tests all mask bits and indexes storage by stride.
    // Read flags in batches once per refresh, never walk the pool per owner.
    let mut batch=[0u8;1024];
    for start in (0..count as usize).step_by(256) {
        let n=(count as usize-start).min(256);
        if !safe_read(flags+start*4,&mut batch[..n*4]) {continue}
        for (i,word) in batch[..n*4].chunks_exact(4).enumerate() {
            if u32::from_le_bytes(word.try_into().unwrap())&mask!=mask {continue}
            let ped=storage+(start+i)*stride as usize;
            let Some(owner)=pointer(ped+0x28) else {continue};
            let Some(Ok(slot))=key(owner).map(|k|owners.binary_search(&k)) else {continue};
            if u32_at(ped+0x9c).is_some_and(|h|h&0x3e0000==0x60000) &&
               u32_at(flags+(start+i)*4).is_some_and(|v|v&mask==mask) &&
               pointer(ped+0x28)==Some(owner) {
                mapped[slot]=ped;
            }
        }
    }
}

pub fn owner_fields(owner:usize)->[Option<usize>;5] {
    [0,8,0x10,0x150,0x158].map(|off|owner.checked_add(off)
        .and_then(bytes).map(usize::from_le_bytes))
}

fn bank(base:usize,ped:usize)->Option<usize> {
    let handle=u32_at(ped+0x9c)? as usize;
    if handle&0x3e0000!=0x60000 {return None}
    let stride=u32_at(base+0xabbeecc)? as usize;
    let ids=pointer(base+0xabbeed8)?;
    let id=u16::from_le_bytes(bytes(ids+2*((handle&0x1ffff)*stride+7))?) as usize;
    if id==65535 {return None}
    let pools=pointer(base+0xabbeee8)?;
    let size=usize::from_le_bytes(bytes(pools+0x78)?);
    if size==0 || size>0x100000 {return None}
    let info=pointer(pools+0x70)?+id*size;
    let index=if u32_at(info+0x154)?==0 {0} else {
        let first=pointer(pointer(info+0x158)?)?;
        (bytes::<1>(first+0x3e8)?[0]>>4) as usize
    };
    Some(pointer(base+0xab566c0)?+index*0x30)
}

fn lookup(table:usize,key:u32)->Option<(u32,u32)> {
    if bytes::<1>(table+0x28)?[0]!=1 {return None}
    let n=u32_at(table+0x18)? as usize;
    if !n.is_power_of_two() || n>0x100000 {return None}
    let buckets=pointer(table+0x20)?;
    for probe in 0..n.min(16) {
        let i=((key as usize>>7)+probe)&(n-1);
        let b=bytes::<208>(buckets+i*208)?;
        for j in 0..16 {
            if b[j]!=(key as u8&127) {continue}
            let off=16+j*12;
            if b[off..off+4]!=key.to_le_bytes() {continue}
            let index=u32::from_le_bytes(b[off+4..off+8].try_into().ok()?) as usize;
            if index>0x1000000 {return None}
            let entry=pointer(table+0x10)?+index*0x58;
            return Some((u32_at(entry+0x18)?,u32_at(entry+4)?))
        }
        if b[..16].iter().any(|&v|v==128) {break}
    }
    None
}


#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Item {
    pub asset:u32,
    pub category:u32,
    pub objects:[usize;3],
    pub cover:u32,
}

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Snapshot {
    pub player:usize,
    pub owner:usize,
    pub handle:u32,
    pub outfit:usize,
    pub items:Vec<Item>,
}

fn category(table:usize,mut key:u32)->Option<u32> {
    for _ in 0..8 {
        let (hash,parent)=lookup(table,key)?;
        if hash!=0 {return Some(hash)}
        if parent==0 || parent==key {return None}
        key=parent;
    }
    None
}

pub fn kit_category(base:usize,player:usize,key:u32)->Option<u32> {
    if base==0 || player==0 || key==0 || key==u32::MAX {return None}
    category(bank(base,player)?,key)
}

// Capture CPU-side identity, never chase retired pointers from a draw job.
// Reject an unstable snapshot. Individual unloaded rows stay visible.
// Diagnostic only. Read a bounded copy, never retain a resolver pointer.
pub fn detail_states(now:&Snapshot)->Option<Vec<(u32,u32,u32)>> {
    let ctx=now.outfit;
    if ctx==0 {return None}
    let n=u32_at(ctx+0x114)? as usize;
    if !(1..=256).contains(&n) {return None}
    let list=pointer(ctx+0x118)?;
    let mut raw=vec![0u8;n*24];
    if !safe_read(list,&mut raw) || pointer(ctx+0x118)?!=list || u32_at(ctx+0x114)? as usize!=n {
        return None;
    }
    let kind=super::details::player_kind(now);
    Some(raw.chunks_exact(24).filter_map(|row|{
        let word=|i:usize|u32::from_le_bytes(row[i..i+4].try_into().unwrap());
        let (asset,cat)=(word(0),word(12));
        (super::details::detail_category(kind,cat) &&
            now.items.iter().any(|i|i.asset==asset && i.category==cat))
            .then(||(asset,word(4),word(8)))
    }).collect())
}

// Inspect an observed draw owner's active outfit context for components whose
// asset was unstubbed by `resolve`. Works for wardrobe previews, cutscene
// copies, and NPCs even when the owner is not in PED_POOL.
pub fn scan_owner_stub(owner:usize,stubbed:&[(usize,[u32;4],usize)])->Option<(u64,Vec<usize>)> {
    if owner==0 || stubbed.is_empty() {return None}
    let data=pointer(owner+0x150)?;
    let outfit=pointer(data+0x2b0).and_then(pointer).map(|x|x+0x78)?;
    let &(_,assets_wanted,n_wanted)=stubbed.iter().find(|e|e.0==outfit)?;
    let wanted=&assets_wanted[..n_wanted.min(assets_wanted.len())];
    if wanted.is_empty() {return None}
    let count=u32_at(data+0x1c)? as usize;
    if !(1..=64).contains(&count) {return None}
    let assets=pointer(data+0x20)?;
    let rows=pointer(data+0x30)?;
    let mut mask=0u64;
    let mut stub_objs=Vec::new();
    let mut other_objs=Vec::new();
    for i in 0..count {
        let addr=assets+i*0x110+0x10;
        let key=u32_at(addr)?;
        let variants=rows+i*0x50;
        let objects:[usize;3]=std::array::from_fn(|j|pointer(variants+j*0x18).unwrap_or(0));
        if u32_at(addr)?!=key {return None}
        if key!=0 && wanted.contains(&key) {
            mask|=1u64<<i;
            for obj in objects {
                if obj!=0 && !stub_objs.contains(&obj) {stub_objs.push(obj);}
            }
        } else {
            for obj in objects {
                if obj!=0 {other_objs.push(obj);}
            }
        }
    }
    if pointer(owner+0x150)?!=data || pointer(data+0x20)?!=assets ||
       pointer(data+0x30)?!=rows || u32_at(data+0x1c)? as usize!=count {
        return None;
    }
    stub_objs.retain(|obj|!other_objs.contains(obj));
    (mask!=0).then_some((mask,stub_objs))
}

pub fn scan(base:usize,player:usize)->Option<Snapshot> {
    if player==0 {return None}
    let handle=u32_at(player+0x9c)?;
    let owner=pointer(player+0x28)?;
    let data=pointer(owner+0x150)?;
    let count=u32_at(data+0x1c)? as usize;
    if !(1..=64).contains(&count) {return None}
    let assets=pointer(data+0x20)?;
    let rows=pointer(data+0x30)?;
    // Log only: cover id per component, u32::MAX when nothing covers it.
    let covers=pointer(owner+0x158).filter(|&g|u32_at(g+0x1c)==Some(count as u32))
        .and_then(|g|pointer(g+0x10));
    let table=bank(base,player)?;
    // The resolver context of the worn outfit, only compared, never dereferenced.
    let outfit=pointer(data+0x2b0).and_then(pointer).map_or(0,|x|x+0x78);
    let mut items=Vec::with_capacity(count);
    for i in 0..count {
        let addr=assets+i*0x110+0x10;
        let key=u32_at(addr)?;
        let variants=rows+i*0x50;
        let objects=std::array::from_fn(|j|pointer(variants+j*0x18).unwrap_or(0));
        let hash=if key==0 || key==u32::MAX {0} else {category(table,key).unwrap_or(0)};
        if u32_at(addr)?!=key {return None}
        items.push(Item{asset:key,category:hash,objects,
            cover:covers.and_then(|c|u32_at(c+i*16)).unwrap_or(u32::MAX)});
    }
    if pointer(player+0x28)?!=owner || u32_at(player+0x9c)?!=handle ||
       pointer(owner+0x150)?!=data || pointer(data+0x20)?!=assets ||
       pointer(data+0x30)?!=rows || u32_at(data+0x1c)? as usize != count ||
       bank(base,player)?!=table {return None}
    Some(Snapshot{player,owner,handle,outfit,items})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_hit_missing_key_and_invalid_table() {
        let mut table=[0usize;6];
        let mut buckets=[0x8080808080808080usize;26];
        let mut entry=[0usize;11];
        let key=0x12345678u32;
        buckets[0]=(buckets[0]&!255)|((key&127) as usize);
        buckets[2]=key as usize;
        entry[3]=0x9925c067;
        table[2]=entry.as_ptr() as usize;
        table[3]=1;
        table[4]=buckets.as_ptr() as usize;
        table[5]=1;
        let addr=table.as_ptr() as usize;
        assert_eq!(lookup(addr,key),Some((0x9925c067,0)));
        assert_eq!(category(addr,key),Some(0x9925c067));
        assert_eq!(lookup(addr,key+128),None);
        table[3]=3; std::hint::black_box(&table);
        assert_eq!(lookup(addr,key),None);
        assert!(pointer(0).is_none());
    }

    #[test]
    fn human_classification_matches_the_is_ped_human_handler() {
        assert!(human_kind(0));
        assert!(human_kind(0xf6a70676));
        assert!(!human_kind(1));
        assert!(!human_kind(0xf6a70677));
        assert!(!human_kind(u32::MAX));
        // Bad or null pointer chains fail closed (unknown), never as human.
        assert_eq!(is_human_ped(0), None);
        assert_eq!(is_human_ped(0x10000), None);
    }

    #[test]
    fn owner_mapping_uses_active_peds_and_ignores_owner_plus_eight() {
        let mut storage=vec![[0usize;32];257];
        let mut flags=vec![0u32;257];
        let mut pool=[0usize;7];
        pool[0]=storage.as_ptr() as usize;
        pool[1]=0x100 | (257usize<<32);
        pool[5]=flags.as_ptr() as usize;
        pool[6]=0x1ffff;
        let addr=pool.as_ptr() as usize;
        let owners=[0x120000,0x140000,0x160000];
        for (i,slot) in [0,1,256].into_iter().enumerate() {
            storage[slot][5]=owners[i];
            storage[slot][0x98/8]=0x60000usize<<32;
            flags[slot]=0x3ffff;
        }
        flags[0]=0x1fffe;
        storage[1][0x98/8]=0;
        std::hint::black_box((&pool,&storage,&flags));
        let mut mapped=Vec::new();
        map_owners(addr,&owners,&mut mapped);
        assert_eq!(mapped,[0,0,storage[256].as_ptr() as usize]);
        let mut owner=[0usize;0x160/8];
        owner[0x158/8]=0x7770000;
        storage[256][5]=owner.as_ptr() as usize;
        std::hint::black_box((&storage,&owner));
        let mut drawn=vec![0x6660000,0x7770000];
        owners_of_gfx(addr,&mut drawn,&mut mapped);
        assert_eq!(drawn,[owner.as_ptr() as usize]);
        storage[256][5]=0;
        std::hint::black_box(&storage);
        map_owners(addr,&owners,&mut mapped);
        assert_eq!(mapped,[0;3]);
    }

    #[test]
    fn unavailable_pool_clears_previous_matches() {
        let mut mapped=vec![0x200000];
        map_owners(0,&[0x120000],&mut mapped);
        assert_eq!(mapped,[0]);
        assert_eq!(owner_fields(usize::MAX),[None;5]);
    }

    #[test]
    fn scan_owner_stub_matches_assets_and_drops_aliased_objects() {
        let outfit_obj=[0usize;0x20];
        let outfit_ptr=outfit_obj.as_ptr() as usize;
        let ctx=outfit_ptr+0x78;
        let mut assets_buf=vec![0u8;3*0x110];
        let put_u32=|buf:&mut [u8],off:usize,v:u32| buf[off..off+4].copy_from_slice(&v.to_le_bytes());
        put_u32(&mut assets_buf,0*0x110+0x10,0x76978833);
        put_u32(&mut assets_buf,1*0x110+0x10,0x7d49e472);
        put_u32(&mut assets_buf,2*0x110+0x10,0x25789079);
        let mut rows_buf=vec![0u8;3*0x50];
        let put_ptr=|buf:&mut [u8],off:usize,v:usize| buf[off..off+8].copy_from_slice(&v.to_le_bytes());
        put_ptr(&mut rows_buf,0*0x50+0x00,0x10_0000);
        put_ptr(&mut rows_buf,0*0x50+0x18,0x20_0000); // shared with non-stubbed index 2
        put_ptr(&mut rows_buf,1*0x50+0x00,0x30_0000);
        put_ptr(&mut rows_buf,2*0x50+0x00,0x20_0000);
        let mut data_buf=vec![0usize;0x2c0/8];
        data_buf[0x18/8]=3usize<<32; // count=3 at +0x1c
        data_buf[0x20/8]=assets_buf.as_ptr() as usize;
        data_buf[0x30/8]=rows_buf.as_ptr() as usize;
        data_buf[0x2b0/8]=(&outfit_ptr as *const usize) as usize;
        let mut owner_buf=vec![0usize;0x160/8];
        owner_buf[0x150/8]=data_buf.as_ptr() as usize;
        std::hint::black_box((&outfit_obj,&outfit_ptr,&assets_buf,&rows_buf,&data_buf,&owner_buf));
        let owner=owner_buf.as_ptr() as usize;
        let stubbed=[(ctx,[0x76978833,0x7d49e472,0,0],2)];
        let (mask,objs)=scan_owner_stub(owner,&stubbed).unwrap();
        assert_eq!(mask,0b011);
        // Unique objects survive; the aliased object 0x20_0000 is excluded.
        assert_eq!(objs,vec![0x10_0000,0x30_0000]);
        // Non-matching outfit context returns None immediately.
        assert_eq!(scan_owner_stub(owner,&[(ctx+8,[0x7d49e472,0,0,0],1)]),None);
        assert_eq!(scan_owner_stub(0,&stubbed),None);
    }
}
