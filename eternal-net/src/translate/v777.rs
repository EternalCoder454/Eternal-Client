//! The layouts the native 26.4 (778) changed from 26.3 (777). Every wire at
//! or below 26.3 reaches 26.3's layout of these packets through its own
//! rewrites (in native registry ids, except a 26.3 wire's own packets, which
//! no older rewrite touches); this lifts them to 26.4's, as the last step.
//! Layouts were checked against the 26.4 and 26.3 server jars' bytecode
//! (`javap`) and against vanilla's own encodings (`codec-fixtures-26.*`).

use pomme_protocol::codec::Reader;
use pomme_protocol::section::{PalettedContainer, Strategy, write_block_biomes};

use super::*;

/// Native-space ids of the packets 26.4 laid out anew.
pub struct Ids777 {
    login_id: u32,
    respawn_id: u32,
    level_chunk_id: u32,
    chunks_biomes_id: u32,
    explode_id: u32,
    move_entity_pos_id: u32,
    move_entity_pos_rot_id: u32,
    entity_position_sync_id: u32,
    level_particles_id: u32,
    transfer_id: u32,
    /// Native `add_entity_motion`, which carries 26.3's explosion knockback.
    add_entity_motion_id: u32,
    /// Native serverbound `player_action`, whose actions 26.4 renumbered.
    pub player_action_id: u32,
    /// A 26.3 wire: its packets still carry 26.3 registry ids, which no
    /// older rewrite remapped.
    wire_ids: bool,
}

impl Ids777 {
    pub fn new(protocol: i32, native: &PacketTable) -> Self {
        use Direction::{Clientbound, Serverbound};
        let id = |dir, name| required_id(native, Phase::Game, dir, name);
        Self {
            login_id: id(Clientbound, "login"),
            respawn_id: id(Clientbound, "respawn"),
            level_chunk_id: id(Clientbound, "level_chunk_with_light"),
            chunks_biomes_id: id(Clientbound, "chunks_biomes"),
            explode_id: id(Clientbound, "explode"),
            move_entity_pos_id: id(Clientbound, "move_entity_pos"),
            move_entity_pos_rot_id: id(Clientbound, "move_entity_pos_rot"),
            entity_position_sync_id: id(Clientbound, "entity_position_sync"),
            level_particles_id: id(Clientbound, "level_particles"),
            transfer_id: id(Clientbound, "transfer"),
            add_entity_motion_id: id(Clientbound, "add_entity_motion"),
            player_action_id: id(Serverbound, "player_action"),
            wire_ids: protocol == 777,
        }
    }

    /// Whether native packet `id` needs lifting.
    pub fn lifts(&self, id: u32) -> bool {
        [
            self.login_id,
            self.respawn_id,
            self.level_chunk_id,
            self.chunks_biomes_id,
            self.explode_id,
            self.move_entity_pos_id,
            self.move_entity_pos_rot_id,
            self.entity_position_sync_id,
            self.transfer_id,
        ]
        .contains(&id)
            || (self.wire_ids && id == self.level_particles_id)
    }
}

impl Translation {
    /// Lifts one frame in 26.3's layout (native id first) to 26.4's. `None`
    /// drops it. An explosion's knockback comes back as an
    /// `add_entity_motion` frame queued in `state.before` to precede it.
    pub fn lift_777(&self, frame: &[u8], state: &mut SessionState) -> Option<Vec<u8>> {
        let ids = self.game_ids.as_ref()?;
        let v = ids.v777.as_ref()?;
        let mut at = 0;
        let id = wire::read_varint(frame, &mut at)?;
        let payload = &frame[at..];
        // A 26.3 wire's ids are its own; anything older was remapped already.
        let remaps = if v.wire_ids {
            self.to_native
        } else {
            RegistryRemaps::to_native(pomme_protocol::version::NATIVE.protocol)?
        };
        match id {
            _ if id == v.login_id => {
                state.player_id = Some(i32::from_be_bytes(payload.get(..4)?.try_into().ok()?));
                lift_login(id, payload)
            }
            _ if id == v.respawn_id => {
                let mut cur = Cursor::new(payload);
                let mut out = Vec::with_capacity(payload.len());
                wire::write_varint(&mut out, id);
                lift_spawn_info(&mut cur, &mut out)?;
                out.extend_from_slice(&payload[cur.position() as usize..]);
                Some(out)
            }
            _ if id == v.level_chunk_id => lift_chunk(id, payload),
            _ if id == v.chunks_biomes_id => lift_chunks_biomes(id, payload),
            _ if id == v.explode_id => {
                let (explode, knockback) = lift_explode(id, payload, ids, remaps, v.wire_ids)?;
                if let (Some(impulse), Some(player)) = (knockback, state.player_id) {
                    let mut motion = Vec::with_capacity(16);
                    wire::write_varint(&mut motion, v.add_entity_motion_id);
                    wire::write_varint(&mut motion, player as u32);
                    wire::write_lp_vec3(&mut motion, impulse);
                    state.before.push(motion.into_boxed_slice());
                }
                Some(explode)
            }
            _ if id == v.move_entity_pos_id || id == v.move_entity_pos_rot_id => {
                lift_move_entity(id, payload)
            }
            _ if id == v.entity_position_sync_id => lift_position_sync(id, payload),
            _ if id == v.level_particles_id => {
                let mut cur = Cursor::new(payload);
                let mut out = Vec::with_capacity(payload.len() + 4);
                wire::write_varint(&mut out, id);
                translate_particles(&mut cur, &mut out, ids, remaps, false)?;
                out.extend_from_slice(&payload[cur.position() as usize..]);
                Some(out)
            }
            _ if id == v.transfer_id => {
                // 26.4 appended a properties map.
                let mut out = Vec::with_capacity(payload.len() + 2);
                wire::write_varint(&mut out, id);
                out.extend_from_slice(payload);
                out.push(0);
                Some(out)
            }
            _ => Some(frame.to_vec()),
        }
    }
}

/// Lowers a native serverbound `player_action` to 26.3's numbering: 26.4
/// inserted `CANCEL_USE_ITEM` at 7, which 26.3 can't send (`false` drops
/// the frame), and moved swap hands and stab up one.
pub fn lower_player_action(frame: &mut [u8]) -> bool {
    let mut pos = 0;
    let _ = wire::read_varint(frame, &mut pos);
    let at = pos;
    match wire::read_varint(frame, &mut pos) {
        Some(7) => false,
        Some(action @ 8..=9) => {
            // Both ids fit one varint byte either way.
            frame[at] = action as u8 - 1;
            true
        }
        _ => true,
    }
}

/// `login`: everything up to the spawn info passes as is.
fn lift_login(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    advance(&mut cur, 5)?; // playerId, hardcore
    for _ in 0..var_u32(&mut cur)? {
        skip_utf(&mut cur)?; // levels
    }
    for _ in 0..3 {
        varint_span(&mut cur)?; // max players, chunk radius, simulation distance
    }
    advance(&mut cur, 3)?; // reducedDebugInfo, showDeathScreen, doLimitedCrafting
    let mut out = Vec::with_capacity(payload.len());
    wire::write_varint(&mut out, id);
    out.extend_from_slice(&payload[..cur.position() as usize]);
    lift_spawn_info(&mut cur, &mut out)?;
    out.extend_from_slice(&payload[cur.position() as usize..]);
    Some(out)
}

/// `CommonPlayerSpawnInfo`: 26.4 dropped the hashed seed after the dimension
/// and `isDebug` before `isFlat`.
fn lift_spawn_info(cur: &mut Cursor<&[u8]>, out: &mut Vec<u8>) -> Option<()> {
    copy_varint(cur, out)?; // dimension type
    copy_utf(cur, out)?; // dimension
    advance(cur, 8)?; // hashed seed
    copy_varint(cur, out)?; // game type
    copy_varint(cur, out)?; // previous game type
    advance(cur, 1)?; // isDebug
    Some(())
}

/// One 26.3 biome container (4³ noise cells) as 26.4's (a biome per block,
/// each block taking its cell's). A global palette is stored at the bits its
/// byte gives, as vanilla writes the bits it holds.
pub fn lift_biomes(cur: &mut Cursor<&[u8]>, out: &mut Vec<u8>) -> Option<()> {
    let at = cur.position() as usize;
    let rest = cur.get_ref().get(at..)?;
    let bits = *rest.first()?;
    // Eternal: a width no registry needs is a malformed packet, refused (it
    // overflowed the shift).
    let registry_size = if bits > 3 {
        1usize.checked_shl(u32::from(bits)).filter(|_| bits <= 31)?
    } else {
        1
    };
    let mut r = Reader::new(rest);
    let cells = PalettedContainer::read(Strategy::Biomes, &mut r, registry_size).ok()?;
    advance(cur, r.pos())?;
    write_block_biomes(&cells, out);
    Some(())
}

/// A run of chunk sections (block states, then biomes) filling `buffer`.
fn lift_sections(buffer: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(buffer);
    let mut out = Vec::with_capacity(buffer.len() + buffer.len() / 4);
    while (cur.position() as usize) < buffer.len() {
        copy_bytes(&mut cur, &mut out, 4)?; // nonEmptyBlockCount, fluidCount
        copy_paletted_container(&mut cur, &mut out, 4096, 8, false)?;
        lift_biomes(&mut cur, &mut out)?;
    }
    Some(out)
}

/// `level_chunk_with_light`: chunk x/z, heightmaps, the section buffer, then
/// block entities and light data, which 26.4 left alone.
fn lift_chunk(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    advance(&mut cur, 8)?;
    skip_heightmaps(&mut cur)?;
    let head_end = cur.position() as usize;
    let len = var_u32(&mut cur)? as usize;
    let at = cur.position() as usize;
    let end = at.checked_add(len).filter(|&e| e <= payload.len())?;
    // A buffer that doesn't parse as sections goes through as it is: the
    // chunk reader rejects it the same either way.
    let sections = lift_sections(&payload[at..end]).unwrap_or_else(|| payload[at..end].to_vec());

    let mut out = Vec::with_capacity(payload.len() + sections.len() - len + 8);
    wire::write_varint(&mut out, id);
    out.extend_from_slice(&payload[..head_end]);
    wire::write_varint(&mut out, sections.len() as u32);
    out.extend_from_slice(&sections);
    out.extend_from_slice(&payload[end..]);
    Some(out)
}

/// `chunks_biomes`: per chunk a packed position and a buffer of every
/// section's biome container.
fn lift_chunks_biomes(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() * 2);
    wire::write_varint(&mut out, id);
    let chunks = copy_varint(&mut cur, &mut out)?;
    for _ in 0..chunks {
        copy_bytes(&mut cur, &mut out, 8)?;
        let len = var_u32(&mut cur)? as usize;
        let at = cur.position() as usize;
        let end = at.checked_add(len).filter(|&e| e <= payload.len())?;
        let mut bcur = Cursor::new(&payload[at..end]);
        let mut lifted = Vec::with_capacity(len * 2);
        while (bcur.position() as usize) < end - at {
            lift_biomes(&mut bcur, &mut lifted)?;
        }
        wire::write_varint(&mut out, lifted.len() as u32);
        out.extend_from_slice(&lifted);
        cur.set_position(end as u64);
    }
    (cur.position() as usize == payload.len()).then_some(out)
}

/// `explode`: 26.3 carries the player's knockback and a `playSound` flag;
/// 26.4 sends the knockback as an `add_entity_motion` first and makes the
/// particle and sound optional. Returns the frame and the knockback. A 26.3
/// wire's particles and sound are remapped here; an older wire's were by its
/// own rewrite, so they're only delimited.
fn lift_explode(
    id: u32,
    payload: &[u8],
    ids: &GameIds,
    remaps: &RegistryRemaps,
    wire_ids: bool,
) -> Option<(Vec<u8>, Option<DVec3>)> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 2);
    wire::write_varint(&mut out, id);
    copy_bytes(&mut cur, &mut out, 32)?; // center, radius, block count
    let knockback = if read_u8(&mut cur)? != 0 {
        let at = cur.position() as usize;
        advance(&mut cur, 24)?;
        let c = |i: usize| f64::from_be_bytes(payload[at + 8 * i..][..8].try_into().unwrap());
        Some(DVec3::new(c(0), c(1), c(2)))
    } else {
        None
    };
    let particle = |cur: &mut Cursor<&[u8]>, out: &mut Vec<u8>| {
        if wire_ids {
            translate_particles(cur, out, ids, remaps, false)
        } else {
            copy_native_particle(cur, out)
        }
    };
    out.push(1);
    particle(&mut cur, &mut out)?;
    let mut sound = Vec::new();
    translate_sound_holder(&mut cur, &mut sound, remaps)?;
    let mut entries = Vec::new();
    let count = copy_varint(&mut cur, &mut entries)?;
    for _ in 0..count {
        particle(&mut cur, &mut entries)?;
        copy_bytes(&mut cur, &mut entries, 8)?; // scaling, speed
        copy_varint(&mut cur, &mut entries)?; // weight
    }
    if read_u8(&mut cur)? != 0 {
        out.push(1);
        out.extend_from_slice(&sound);
    } else {
        out.push(0);
    }
    out.extend_from_slice(&entries);
    (cur.position() as usize == payload.len()).then_some((out, knockback))
}

/// Copies one particle already in native ids and layout.
fn copy_native_particle(cur: &mut Cursor<&[u8]>, out: &mut Vec<u8>) -> Option<()> {
    let at = cur.position() as usize;
    let mut r = Reader::new(cur.get_ref().get(at..)?);
    ItemCodec::native()
        .skip(&mut r, &pomme_protocol::item::PARTICLE_26_4)
        .ok()?;
    out.extend_from_slice(&cur.get_ref()[at..at + r.pos()]);
    advance(cur, r.pos())
}

/// `move_entity_pos(_rot)`: a stepped move (`stepCount` in the flags above
/// bit 0) gained a `startImmediately` bool ahead of its steps.
fn lift_move_entity(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    varint_span(&mut cur)?; // entity
    let flags = var_u32(&mut cur)?;
    let at = cur.position() as usize;
    let mut out = Vec::with_capacity(payload.len() + 2);
    wire::write_varint(&mut out, id);
    out.extend_from_slice(&payload[..at]);
    if flags >> 1 > 0 {
        out.push(0);
    }
    out.extend_from_slice(&payload[at..]);
    Some(out)
}

/// `entity_position_sync`: a stepped path gained a trailing
/// `startImmediately`, and the packet a head rotation 26.3 doesn't sync,
/// taken as the body's.
fn lift_position_sync(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 6);
    wire::write_varint(&mut out, id);
    copy_varint(&mut cur, &mut out)?; // entity
    match copy_varint(&mut cur, &mut out)? {
        0 => copy_bytes(&mut cur, &mut out, 24)?,
        1 => {
            for _ in 0..copy_varint(&mut cur, &mut out)? {
                copy_bytes(&mut cur, &mut out, 24)?;
                copy_varint(&mut cur, &mut out)?;
            }
            out.push(0); // startImmediately
        }
        _ => return None,
    }
    let y_rot_at = cur.position() as usize;
    copy_bytes(&mut cur, &mut out, 8)?; // yRot, xRot
    out.extend_from_slice(&payload[y_rot_at..y_rot_at + 4]); // yHeadRot
    copy_bytes(&mut cur, &mut out, 1)?; // onGround
    (cur.position() as usize == payload.len()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container_26_3(values: &[u32]) -> Vec<u8> {
        let mut c = PalettedContainer::new(Strategy::Biomes);
        for (cell, &v) in values.iter().enumerate() {
            let cell = cell as u32;
            c.get_and_set(cell & 3, cell >> 4, (cell >> 2) & 3, v, 64);
        }
        let mut out = Vec::new();
        c.write(&mut out);
        out
    }

    fn lifted(values: &[u32]) -> PalettedContainer {
        let bytes = container_26_3(values);
        let mut cur = Cursor::new(&bytes[..]);
        let mut out = Vec::new();
        lift_biomes(&mut cur, &mut out).unwrap();
        assert_eq!(cur.position() as usize, bytes.len());
        let mut r = Reader::new(&out);
        let cells = pomme_protocol::section::read_block_biomes(&mut r, 64).unwrap();
        r.ensure_eof().unwrap();
        cells
    }

    #[test]
    fn a_single_biome_section_stays_single() {
        assert_eq!(lifted(&[7; 64]).single_value(), Some(7));
    }

    #[test]
    fn each_noise_cell_keeps_its_biome() {
        let values: Vec<u32> = (0..64).map(|i| (i % 5) + 10).collect();
        let cells = lifted(&values);
        for cell in 0..64u32 {
            let (x, z, y) = (cell & 3, (cell >> 2) & 3, cell >> 4);
            assert_eq!(
                cells.get(x, y, z),
                values[cell as usize],
                "cell {x} {y} {z}"
            );
        }
    }

    #[test]
    fn many_biomes_use_a_list_palette() {
        let values: Vec<u32> = (0..64).collect();
        let cells = lifted(&values);
        assert_eq!(cells.get(3, 3, 3), 63);
        assert_eq!(cells.get(1, 0, 2), 9);
    }

    #[test]
    fn player_actions_lower_to_26_3() {
        let mut swap = [9, 8, 0];
        assert!(lower_player_action(&mut swap));
        assert_eq!(swap, [9, 7, 0]);
        let mut cancel = [9, 7, 0];
        assert!(!lower_player_action(&mut cancel));
        let mut drop_item = [9, 4, 0];
        assert!(lower_player_action(&mut drop_item));
        assert_eq!(drop_item, [9, 4, 0]);
    }

    #[test]
    fn a_stepped_position_sync_gains_its_flag_and_head() {
        let mut payload = vec![7, 1, 1];
        payload.extend([0u8; 24]);
        payload.push(3);
        payload.extend(45.0f32.to_be_bytes());
        payload.extend((-10.0f32).to_be_bytes());
        payload.push(1);
        let out = lift_position_sync(5, &payload).unwrap();
        let mut expected = vec![5, 7, 1, 1];
        expected.extend([0u8; 24]);
        expected.extend([3, 0]);
        expected.extend(45.0f32.to_be_bytes());
        expected.extend((-10.0f32).to_be_bytes());
        expected.extend(45.0f32.to_be_bytes());
        expected.push(1);
        assert_eq!(out, expected);
    }
}
