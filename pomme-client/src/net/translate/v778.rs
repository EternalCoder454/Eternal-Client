//! The layouts 26.4 (778) changed, for a 26.4 wire. 26.4 is newer than the
//! native 26.3, so its clientbound frames are lowered to 26.3's layout (what
//! 26.3 can't hold is dropped or defaulted) and the client's serverbound
//! frames are lifted to 26.4's. Layouts were checked against the 26.4 and 26.3
//! server jars' bytecode (`javap`); Eternal Client keeps this gate until
//! upstream Pomme moves its native version to 26.4.

use super::*;

/// A chunk section's biomes: 26.4 sends one per block (`PalettedContainer`
/// `Strategy.createForBiomes`, `bitsPerAxis` 4), 26.3 one per 4x4x4 noise
/// cell.
const BIOMES_26_4: usize = 4096;
const BIOMES_26_3: usize = 64;

/// The biome at each 26.3 noise cell's centre block, `(4i+2, 4j+2, 4k+2)`,
/// read straight from a 26.4 container (16³, `y*256 + z*16 + x`) without
/// unpacking its other 4032 values. Bits 0 is a single value, 1-4 linear
/// and 5-8 hash-map palettes stored at exactly those bits, and above that
/// the global palette, stored at `ceillog2(biomes)` bits whatever the byte
/// says. Values never span longs (`SimpleBitStorage`), in big-endian longs
/// with no length prefix.
fn sample_biomes_26_4(cur: &mut Cursor<&[u8]>, biome_count: usize) -> Option<[u32; BIOMES_26_3]> {
    let bits = read_u8(cur)?;
    if bits == 0 {
        return Some([var_u32(cur)?; BIOMES_26_3]);
    }
    let mut palette = [0u32; 256];
    let palette_len = if bits <= 8 {
        let len = var_u32(cur)? as usize;
        if len > palette.len() {
            return None;
        }
        for slot in &mut palette[..len] {
            *slot = var_u32(cur)?;
        }
        Some(len)
    } else {
        None
    };
    let storage_bits = if bits <= 8 {
        u32::from(bits)
    } else {
        ceil_log2(biome_count)
    };
    if storage_bits == 0 {
        return None;
    }
    let per_long = (64 / storage_bits) as usize;
    let len = BIOMES_26_4.div_ceil(per_long) * 8;
    let at = cur.position() as usize;
    let data = cur.get_ref().get(at..)?.get(..len)?;
    advance(cur, len)?;
    let mask = (1u64 << storage_bits) - 1;
    let mut cells = [0u32; BIOMES_26_3];
    for (index, cell) in cells.iter_mut().enumerate() {
        let (x, z, y) = (index & 3, (index >> 2) & 3, index >> 4);
        let block = (4 * y + 2) * 256 + (4 * z + 2) * 16 + (4 * x + 2);
        let word = data[block / per_long * 8..][..8].try_into().ok()?;
        let shift = (block % per_long) as u32 * storage_bits;
        let value = ((u64::from_be_bytes(word) >> shift) & mask) as u32;
        *cell = match palette_len {
            Some(len) => *palette[..len].get(value as usize)?,
            None => value,
        };
    }
    Some(cells)
}

/// 26.3's 64-entry biome container (`(y<<2 | z)<<2 | x`): one value, a
/// linear palette at 1-3 bits, or the global palette at `ceillog2(biomes)`.
fn write_biomes_26_3(out: &mut Vec<u8>, values: &[u32], biome_count: usize) {
    let mut palette: Vec<u32> = Vec::new();
    for &v in values {
        if !palette.contains(&v) {
            palette.push(v);
        }
    }
    match palette.len() {
        0 | 1 => {
            out.push(0);
            wire::write_varint(out, palette.first().copied().unwrap_or(0));
        }
        n if n <= 8 => {
            let bits = ceil_log2(n).max(1);
            out.push(bits as u8);
            wire::write_varint(out, n as u32);
            for &v in &palette {
                wire::write_varint(out, v);
            }
            let indices: Vec<u32> = values
                .iter()
                .map(|v| palette.iter().position(|p| p == v).unwrap_or(0) as u32)
                .collect();
            pack(out, &indices, bits);
        }
        _ => {
            let bits = ceil_log2(biome_count.max(palette.len())).max(4);
            out.push(bits as u8);
            pack(out, values, bits);
        }
    }
}

/// Lowers one 26.4 biome container to 26.3's: each noise cell takes the
/// biome of the block at its center, `(4i+2, 4j+2, 4k+2)`. 26.4 resolves a
/// block's biome by vanilla's fuzzed zoom on the server, whose offsets never
/// leave the cell for the center block, so this recovers the noise biome
/// the 26.3 client zooms itself.
pub(super) fn lower_biomes(
    cur: &mut Cursor<&[u8]>,
    out: &mut Vec<u8>,
    biome_count: usize,
) -> Option<()> {
    let cells = sample_biomes_26_4(cur, biome_count)?;
    write_biomes_26_3(out, &cells, biome_count);
    Some(())
}

/// Lowers a run of chunk sections (block states, then biomes) ending at the
/// cursor's end, as `level_chunk_with_light` packs them.
pub(super) fn lower_sections(buffer: &[u8], biome_count: usize) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(buffer);
    let mut out = Vec::with_capacity(buffer.len());
    while (cur.position() as usize) < buffer.len() {
        copy_bytes(&mut cur, &mut out, 4)?; // nonEmptyBlockCount, fluidCount
        copy_paletted_container(&mut cur, &mut out, 4096, 8, false)?;
        lower_biomes(&mut cur, &mut out, biome_count)?;
    }
    Some(out)
}

/// `level_chunk_with_light`: chunk x/z, heightmaps, the section buffer, then
/// block entities and light data, which 26.4 left alone.
pub(super) fn lower_chunk(id: u32, payload: &[u8], biome_count: usize) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    advance(&mut cur, 8)?;
    skip_heightmaps(&mut cur)?;
    let head_end = cur.position() as usize;
    let len = var_u32(&mut cur)? as usize;
    let at = cur.position() as usize;
    let end = at.checked_add(len).filter(|&e| e <= payload.len())?;
    let sections = lower_sections(&payload[at..end], biome_count)?;

    let mut out = Vec::with_capacity(payload.len());
    wire::write_varint(&mut out, id);
    out.extend_from_slice(&payload[..head_end]);
    wire::write_varint(&mut out, sections.len() as u32);
    out.extend_from_slice(&sections);
    out.extend_from_slice(&payload[end..]);
    Some(out)
}

/// `chunks_biomes`: per chunk a packed position and a buffer of every
/// section's biome container.
pub(super) fn lower_chunks_biomes(id: u32, payload: &[u8], biome_count: usize) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len());
    wire::write_varint(&mut out, id);
    let chunks = copy_varint(&mut cur, &mut out)?;
    for _ in 0..chunks {
        copy_bytes(&mut cur, &mut out, 8)?;
        let len = var_u32(&mut cur)? as usize;
        let at = cur.position() as usize;
        let end = at.checked_add(len).filter(|&e| e <= payload.len())?;
        let mut bcur = Cursor::new(&payload[at..end]);
        let mut lowered = Vec::with_capacity(len / 8);
        while (bcur.position() as usize) < end - at {
            lower_biomes(&mut bcur, &mut lowered, biome_count)?;
        }
        wire::write_varint(&mut out, lowered.len() as u32);
        out.extend_from_slice(&lowered);
        cur.set_position(end as u64);
    }
    (cur.position() as usize == payload.len()).then_some(out)
}

/// `Mth.ceillog2`: the bits that hold `n` distinct values.
fn ceil_log2(n: usize) -> u32 {
    if n <= 1 {
        0
    } else {
        usize::BITS - (n - 1).leading_zeros()
    }
}

/// `SimpleBitStorage`: values packed low bits first, never spanning longs,
/// into big-endian longs with no length prefix.
#[cfg(test)]
fn unpack(cur: &mut Cursor<&[u8]>, entries: usize, bits: u32) -> Option<Vec<u32>> {
    let per_long = (64 / bits) as usize;
    let longs = entries.div_ceil(per_long);
    let mask = (1u64 << bits) - 1;
    let mut values = Vec::with_capacity(entries);
    for _ in 0..longs {
        let mut word = [0u8; 8];
        word.copy_from_slice(cur.get_ref().get(cur.position() as usize..)?.get(..8)?);
        advance(cur, 8)?;
        let word = u64::from_be_bytes(word);
        for slot in 0..per_long {
            if values.len() == entries {
                break;
            }
            values.push(((word >> (slot as u32 * bits)) & mask) as u32);
        }
    }
    Some(values)
}

fn pack(out: &mut Vec<u8>, values: &[u32], bits: u32) {
    let per_long = (64 / bits) as usize;
    for chunk in values.chunks(per_long) {
        let word = chunk.iter().enumerate().fold(0u64, |w, (slot, &v)| {
            w | (u64::from(v) << (slot as u32 * bits))
        });
        out.extend_from_slice(&word.to_be_bytes());
    }
}

/// Native-space dispatch ids (and wire-space ids, where noted) for the
/// packets 26.4 laid out anew.
pub(super) struct Ids778 {
    /// Wire clientbound `add_entity_motion`, which 26.3 lacks: its impulse
    /// is carried into the next `explode`'s player knockback.
    pub(super) add_entity_motion_wire_id: u32,
    login_id: u32,
    respawn_id: u32,
    level_chunk_id: u32,
    chunks_biomes_id: u32,
    explode_id: u32,
    move_entity_pos_id: u32,
    move_entity_pos_rot_id: u32,
    entity_position_sync_id: u32,
    level_particles_id: u32,
    commands_id: u32,
    transfer_id: u32,
    /// Native serverbound `player_action`, whose actions 26.4 renumbered.
    pub(super) player_action_id: u32,
    /// Wire configuration `registry_data`, for the biome count.
    registry_data_wire_id: u32,
    /// Wire particle `freezing`, which 26.3 lacks; shown as `snowflake`.
    pub(super) freezing_wire_id: Option<u32>,
    pub(super) snowflake_id: Option<u32>,
    /// What an `explode` without a particle or a sound gets in 26.3.
    explosion_particle_id: u32,
    silent_sound_id: u32,
}

impl Ids778 {
    pub(super) fn new(table: &PacketTable, native: &PacketTable, wire: &RegistryTable) -> Self {
        use Direction::{Clientbound, Serverbound};
        let id = |dir, name| required_id(native, Phase::Game, dir, name);
        let registries = RegistryTable::native();
        Self {
            add_entity_motion_wire_id: required_id(
                table,
                Phase::Game,
                Clientbound,
                "add_entity_motion",
            ),
            login_id: id(Clientbound, "login"),
            respawn_id: id(Clientbound, "respawn"),
            level_chunk_id: id(Clientbound, "level_chunk_with_light"),
            chunks_biomes_id: id(Clientbound, "chunks_biomes"),
            explode_id: id(Clientbound, "explode"),
            move_entity_pos_id: id(Clientbound, "move_entity_pos"),
            move_entity_pos_rot_id: id(Clientbound, "move_entity_pos_rot"),
            entity_position_sync_id: id(Clientbound, "entity_position_sync"),
            level_particles_id: id(Clientbound, "level_particles"),
            commands_id: id(Clientbound, "commands"),
            transfer_id: id(Clientbound, "transfer"),
            player_action_id: id(Serverbound, "player_action"),
            registry_data_wire_id: required_id(
                table,
                Phase::Configuration,
                Clientbound,
                "registry_data",
            ),
            freezing_wire_id: wire.id_of(ClientRegistry::ParticleType, "freezing"),
            snowflake_id: registries.id_of(ClientRegistry::ParticleType, "snowflake"),
            explosion_particle_id: registries
                .id_of(ClientRegistry::ParticleType, "explosion")
                .expect("native explosion particle"),
            silent_sound_id: registries
                .id_of(ClientRegistry::SoundEvent, "intentionally_empty")
                .expect("native intentionally_empty sound"),
        }
    }

    /// The native clientbound ids [`Translation::rewrite_778`] handles.
    pub(super) fn handles(&self, id: u32) -> bool {
        [
            self.login_id,
            self.respawn_id,
            self.level_chunk_id,
            self.chunks_biomes_id,
            self.explode_id,
            self.move_entity_pos_id,
            self.move_entity_pos_rot_id,
            self.entity_position_sync_id,
            self.level_particles_id,
            self.commands_id,
            self.transfer_id,
        ]
        .contains(&id)
    }

    /// Notes what a configuration frame tells the game rewrites: the biome
    /// registry's size, which sizes 26.3's global biome palette. `false`
    /// drops the frame: registries 26.3 doesn't sync.
    pub(super) fn observe_config(&self, raw: &[u8], state: &mut SessionState) -> bool {
        let mut pos = 0;
        if wire::read_varint(raw, &mut pos) != Some(self.registry_data_wire_id) {
            return true;
        }
        let mut cur = Cursor::new(&raw[pos..]);
        let Some(name) = read_utf(&mut cur) else {
            return true;
        };
        match name.as_str() {
            "minecraft:worldgen/biome" => {
                if let Some(count) = var_u32(&mut cur) {
                    state.biome_count = count as usize;
                }
                true
            }
            "minecraft:block_sound_set" | "minecraft:dispense_behavior" => {
                tracing::debug!("Dropping 26.4-only registry {name}");
                false
            }
            _ => true,
        }
    }

    /// Takes in a wire `add_entity_motion`: the local player's impulse waits
    /// for the `explode` it precedes; any other is dropped, since 26.3's
    /// `set_entity_motion` sets velocity where this adds to it.
    pub(super) fn observe_entity_motion(&self, payload: &[u8], state: &mut SessionState) {
        let mut pos = 0;
        let Some(entity) = wire::read_varint(payload, &mut pos) else {
            return;
        };
        let Some(impulse) = wire::read_lp_vec3(payload, &mut pos) else {
            return;
        };
        if state.player_id == Some(entity as i32) {
            *state.knockback.get_or_insert(DVec3::ZERO) += impulse;
        }
    }
}

impl Translation {
    /// Lowers one 26.4 clientbound game packet, native id `id`, to 26.3's
    /// layout.
    pub(super) fn rewrite_778(
        &self,
        id: u32,
        payload: &[u8],
        state: &mut SessionState,
    ) -> Option<Vec<u8>> {
        let ids = self.game_ids.as_ref()?;
        let v = ids.v778.as_ref()?;
        let biomes = state.biome_count.max(1);
        match id {
            _ if id == v.login_id => {
                state.player_id = Some(i32::from_be_bytes(payload.get(..4)?.try_into().ok()?));
                state.knockback = None;
                lower_login(id, payload)
            }
            _ if id == v.respawn_id => {
                let mut cur = Cursor::new(payload);
                let mut out = Vec::with_capacity(payload.len() + 10);
                wire::write_varint(&mut out, id);
                lower_spawn_info(&mut cur, &mut out)?;
                out.extend_from_slice(&payload[cur.position() as usize..]);
                Some(out)
            }
            _ if id == v.level_chunk_id => lower_chunk(id, payload, biomes),
            _ if id == v.chunks_biomes_id => lower_chunks_biomes(id, payload, biomes),
            _ if id == v.explode_id => {
                lower_explode(id, payload, v, ids, self.to_native, state.knockback.take())
            }
            _ if id == v.move_entity_pos_id || id == v.move_entity_pos_rot_id => {
                lower_move_entity(id, payload)
            }
            _ if id == v.entity_position_sync_id => lower_position_sync(id, payload),
            _ if id == v.level_particles_id => {
                let mut cur = Cursor::new(payload);
                let mut out = Vec::with_capacity(payload.len() + 1);
                wire::write_varint(&mut out, id);
                translate_particles(&mut cur, &mut out, ids, self.to_native, false)?;
                out.extend_from_slice(&payload[cur.position() as usize..]);
                Some(out)
            }
            _ if id == v.commands_id => lower_commands(id, payload),
            _ if id == v.transfer_id => {
                // 26.4 appended a properties map; 26.3 has nowhere to put it.
                let mut cur = Cursor::new(payload);
                skip_utf(&mut cur)?;
                varint_span(&mut cur)?;
                let mut out = Vec::with_capacity(payload.len());
                wire::write_varint(&mut out, id);
                out.extend_from_slice(&payload[..cur.position() as usize]);
                Some(out)
            }
            _ => None,
        }
    }
}

/// Raises a native serverbound `player_action` to 26.4's, which inserted
/// `CANCEL_USE_ITEM` at 7: 26.3's 7 and 8 (swap hands, stab) move up one.
pub(super) fn raise_player_action(frame: &mut [u8]) {
    let mut pos = 0;
    let _ = wire::read_varint(frame, &mut pos);
    let at = pos;
    if let Some(action @ 7..=8) = wire::read_varint(frame, &mut pos) {
        // Both ids fit one varint byte either way.
        frame[at] = action as u8 + 1;
    }
}

/// `login`: everything up to the spawn info passes as is.
fn lower_login(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    advance(&mut cur, 5)?; // playerId, hardcore
    for _ in 0..var_u32(&mut cur)? {
        skip_utf(&mut cur)?; // levels
    }
    for _ in 0..3 {
        varint_span(&mut cur)?; // max players, chunk radius, simulation distance
    }
    advance(&mut cur, 3)?; // reducedDebugInfo, showDeathScreen, doLimitedCrafting
    let mut out = Vec::with_capacity(payload.len() + 10);
    wire::write_varint(&mut out, id);
    out.extend_from_slice(&payload[..cur.position() as usize]);
    lower_spawn_info(&mut cur, &mut out)?;
    out.extend_from_slice(&payload[cur.position() as usize..]);
    Some(out)
}

/// `CommonPlayerSpawnInfo`: 26.4 dropped the hashed seed after the dimension
/// and `isDebug` before `isFlat`. A zero seed only shifts 26.3's biome zoom
/// noise.
fn lower_spawn_info(cur: &mut Cursor<&[u8]>, out: &mut Vec<u8>) -> Option<()> {
    copy_varint(cur, out)?; // dimension type
    copy_utf(cur, out)?; // dimension
    out.extend_from_slice(&[0; 8]);
    copy_varint(cur, out)?; // game type
    copy_varint(cur, out)?; // previous game type
    out.push(0);
    Some(())
}

/// `explode`: 26.4 made the particle and sound optional, and moved the
/// player's knockback into a preceding `add_entity_motion` and `playSound`
/// into whether a sound is sent.
fn lower_explode(
    id: u32,
    payload: &[u8],
    v: &Ids778,
    ids: &GameIds,
    remaps: &RegistryRemaps,
    knockback: Option<DVec3>,
) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 32);
    wire::write_varint(&mut out, id);
    copy_bytes(&mut cur, &mut out, 32)?; // center, radius, block count
    match knockback {
        Some(k) => {
            out.push(1);
            for c in [k.x, k.y, k.z] {
                out.extend_from_slice(&c.to_be_bytes());
            }
        }
        None => out.push(0),
    }
    if read_u8(&mut cur)? != 0 {
        translate_particles(&mut cur, &mut out, ids, remaps, false)?;
    } else {
        wire::write_varint(&mut out, v.explosion_particle_id);
    }
    let sound = read_u8(&mut cur)? != 0;
    if sound {
        translate_sound_holder(&mut cur, &mut out, remaps)?;
    } else {
        wire::write_varint(&mut out, v.silent_sound_id + 1);
    }
    let entries = var_u32(&mut cur)?;
    wire::write_varint(&mut out, entries);
    for _ in 0..entries {
        translate_particles(&mut cur, &mut out, ids, remaps, false)?;
        copy_bytes(&mut cur, &mut out, 8)?; // scaling, speed
        copy_varint(&mut cur, &mut out)?; // weight
    }
    out.push(u8::from(sound));
    (cur.position() as usize == payload.len()).then_some(out)
}

/// `move_entity_pos(_rot)`: a stepped move (`stepCount` in the flags above
/// bit 0) gained a `startImmediately` bool ahead of its steps.
fn lower_move_entity(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    varint_span(&mut cur)?; // entity
    let flags = var_u32(&mut cur)?;
    let at = cur.position() as usize;
    let mut out = Vec::with_capacity(payload.len() + 1);
    wire::write_varint(&mut out, id);
    out.extend_from_slice(&payload[..at]);
    let skip = usize::from(flags >> 1 > 0);
    out.extend_from_slice(payload.get(at + skip..)?);
    Some(out)
}

/// `entity_position_sync`: a stepped path gained a trailing
/// `startImmediately`, and the packet a head rotation 26.3 doesn't sync
/// here.
fn lower_position_sync(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 1);
    wire::write_varint(&mut out, id);
    copy_varint(&mut cur, &mut out)?; // entity
    match copy_varint(&mut cur, &mut out)? {
        0 => copy_bytes(&mut cur, &mut out, 24)?,
        1 => {
            for _ in 0..copy_varint(&mut cur, &mut out)? {
                copy_bytes(&mut cur, &mut out, 24)?;
                copy_varint(&mut cur, &mut out)?;
            }
            advance(&mut cur, 1)?; // startImmediately
        }
        _ => return None,
    }
    copy_bytes(&mut cur, &mut out, 8)?; // yRot, xRot
    advance(&mut cur, 4)?; // yHeadRot
    copy_bytes(&mut cur, &mut out, 1)?; // onGround
    (cur.position() as usize == payload.len()).then_some(out)
}

/// `commands`: 26.4 renamed and renumbered every argument parser
/// (alphabetical, no `brigadier:`), split `brigadier:string` in three, added
/// `pattern`, gave `time` a max, `vec2`/`vec3` their `centerCorrect` and six
/// parsers a context key set, and sends
/// suggestions as a registry id rather than a name.
fn lower_commands(id: u32, payload: &[u8]) -> Option<Vec<u8>> {
    let wire = RegistryTable::for_protocol(778)?;
    let native = RegistryTable::native();
    let native_id = |name: &str| native.id_of(ClientRegistry::CommandArgumentType, name);
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 64);
    wire::write_varint(&mut out, id);
    for _ in 0..copy_varint(&mut cur, &mut out)? {
        let flags = read_u8(&mut cur)?;
        out.push(flags);
        for _ in 0..copy_varint(&mut cur, &mut out)? {
            copy_varint(&mut cur, &mut out)?; // child
        }
        if flags & 0x08 != 0 {
            copy_varint(&mut cur, &mut out)?; // redirect
        }
        let node_type = flags & 0x03;
        if node_type == 1 || node_type == 2 {
            copy_utf(&mut cur, &mut out)?; // name
        }
        if node_type != 2 {
            continue;
        }
        let parser = wire.name_of(ClientRegistry::CommandArgumentType, var_u32(&mut cur)?)?;
        match parser {
            "word" | "quoted_string" | "greedy_string" | "pattern" => {
                wire::write_varint(&mut out, native_id("brigadier:string")?);
                wire::write_varint(
                    &mut out,
                    match parser {
                        "quoted_string" => 1,
                        "greedy_string" => 2,
                        _ => 0,
                    },
                );
                if parser == "pattern" {
                    skip_utf(&mut cur)?; // the regex
                    skip_optional(&mut cur, skip_nbt)?; // its error message
                }
            }
            "time" => {
                wire::write_varint(&mut out, native_id("time")?);
                let bounds = read_u8(&mut cur)?;
                let min = if bounds & 1 != 0 {
                    read_i32(&mut cur)?
                } else {
                    0
                };
                if bounds & 2 != 0 {
                    advance(&mut cur, 4)?;
                }
                out.extend_from_slice(&min.to_be_bytes());
            }
            "bool" | "float" | "double" | "integer" | "long" => {
                wire::write_varint(&mut out, native_id(&format!("brigadier:{parser}"))?);
                let at = cur.position() as usize;
                skip_parser_properties(&mut cur, &format!("brigadier:{parser}"))?;
                out.extend_from_slice(&payload[at..cur.position() as usize]);
            }
            "context_float_provider"
            | "context_int_provider"
            | "loot_modifier"
            | "loot_predicate"
            | "loot_table"
            | "slot_source" => {
                wire::write_varint(&mut out, native_id(parser)?);
                varint_span(&mut cur)?; // context key set
            }
            "vec2" | "vec3" => {
                // 26.4 syncs `centerCorrect`, which 26.3 kept server-side.
                wire::write_varint(&mut out, native_id(parser)?);
                advance(&mut cur, 1)?;
            }
            _ => {
                wire::write_varint(&mut out, native_id(parser)?);
                let at = cur.position() as usize;
                skip_parser_properties(&mut cur, parser)?;
                out.extend_from_slice(&payload[at..cur.position() as usize]);
            }
        }
        if flags & 0x10 != 0 {
            let suggestion = match var_u32(&mut cur)? {
                1 => "minecraft:available_sounds",
                2 => "minecraft:summonable_entities",
                3 => "minecraft:post_effects",
                4 => {
                    // Literal suggestions: the server answers instead.
                    for _ in 0..var_u32(&mut cur)? {
                        skip_utf(&mut cur)?;
                    }
                    "minecraft:ask_server"
                }
                _ => "minecraft:ask_server",
            };
            wire::write_utf(&mut out, suggestion);
        }
    }
    copy_varint(&mut cur, &mut out)?; // root index
    (cur.position() as usize == payload.len()).then_some(out)
}

fn read_utf(cur: &mut Cursor<&[u8]>) -> Option<String> {
    let len = var_u32(cur)? as usize;
    let at = cur.position() as usize;
    let bytes = cur.get_ref().get(at..at.checked_add(len)?)?;
    advance(cur, len)?;
    String::from_utf8(bytes.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container_26_4(values: &[u32], biome_count: usize) -> Vec<u8> {
        let mut palette: Vec<u32> = Vec::new();
        for &v in values {
            if !palette.contains(&v) {
                palette.push(v);
            }
        }
        let mut out = Vec::new();
        if palette.len() == 1 {
            out.push(0);
            wire::write_varint(&mut out, palette[0]);
            return out;
        }
        if palette.len() <= 256 {
            let bits = ceil_log2(palette.len()).max(1);
            out.push(bits as u8);
            wire::write_varint(&mut out, palette.len() as u32);
            for &v in &palette {
                wire::write_varint(&mut out, v);
            }
            let indices: Vec<u32> = values
                .iter()
                .map(|v| palette.iter().position(|p| p == v).unwrap() as u32)
                .collect();
            pack(&mut out, &indices, bits);
        } else {
            let bits = ceil_log2(biome_count);
            out.push(bits as u8);
            pack(&mut out, values, bits);
        }
        out
    }

    fn read_26_3(bytes: &[u8], biome_count: usize) -> Vec<u32> {
        let mut cur = Cursor::new(bytes);
        let bits = read_u8(&mut cur).unwrap();
        if bits == 0 {
            return vec![var_u32(&mut cur).unwrap(); BIOMES_26_3];
        }
        if bits <= 3 {
            let n = var_u32(&mut cur).unwrap();
            let palette: Vec<u32> = (0..n).map(|_| var_u32(&mut cur).unwrap()).collect();
            let raw = unpack(&mut cur, BIOMES_26_3, u32::from(bits)).unwrap();
            assert_eq!(cur.position() as usize, bytes.len());
            return raw.into_iter().map(|i| palette[i as usize]).collect();
        }
        let raw = unpack(&mut cur, BIOMES_26_3, ceil_log2(biome_count)).unwrap();
        assert_eq!(cur.position() as usize, bytes.len());
        raw
    }

    /// A section whose noise cells each hold one biome, but whose blocks
    /// near cell edges were zoomed into a neighbour, as the server's fuzzed
    /// zoom does.
    fn zoomed_section(cell_biome: impl Fn(usize, usize, usize) -> u32) -> Vec<u32> {
        let mut blocks = vec![0; BIOMES_26_4];
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    let edge = x % 4 == 0 && x > 0;
                    let cx = if edge { x / 4 - 1 } else { x / 4 };
                    blocks[y * 256 + z * 16 + x] = cell_biome(cx, y / 4, z / 4);
                }
            }
        }
        blocks
    }

    fn lowered(blocks: &[u32], biome_count: usize) -> Vec<u32> {
        let bytes = container_26_4(blocks, biome_count);
        let mut cur = Cursor::new(&bytes[..]);
        let mut out = Vec::new();
        lower_biomes(&mut cur, &mut out, biome_count).unwrap();
        assert_eq!(cur.position() as usize, bytes.len());
        read_26_3(&out, biome_count)
    }

    #[test]
    fn a_single_biome_section_stays_single() {
        let out = {
            let bytes = container_26_4(&[7; BIOMES_26_4], 64);
            let mut out = Vec::new();
            lower_biomes(&mut Cursor::new(&bytes[..]), &mut out, 64).unwrap();
            out
        };
        assert_eq!(out, [0, 7]);
    }

    #[test]
    fn each_noise_cell_keeps_its_biome() {
        let biome = |x: usize, y: usize, z: usize| ((x + y + z) % 3) as u32 + 10;
        let cells = lowered(&zoomed_section(biome), 64);
        for (index, &cell) in cells.iter().enumerate() {
            let (x, z, y) = (index & 3, (index >> 2) & 3, index >> 4);
            assert_eq!(cell, biome(x, y, z), "cell {x} {y} {z}");
        }
    }

    #[test]
    fn many_biomes_use_the_global_palette() {
        let biome = |x: usize, y: usize, z: usize| (x + 4 * z + 16 * y) as u32;
        let cells = lowered(&zoomed_section(biome), 100);
        assert_eq!(cells, (0..64).collect::<Vec<u32>>());
    }

    #[test]
    fn chunks_biomes_lowers_every_section() {
        let mut payload = Vec::new();
        wire::write_varint(&mut payload, 1);
        payload.extend_from_slice(&42i64.to_be_bytes());
        let mut sections = container_26_4(&[3; BIOMES_26_4], 64);
        sections.extend(container_26_4(&zoomed_section(|x, _, _| x as u32), 64));
        wire::write_varint(&mut payload, sections.len() as u32);
        payload.extend_from_slice(&sections);

        let out = lower_chunks_biomes(9, &payload, 64).unwrap();
        let mut cur = Cursor::new(&out[..]);
        assert_eq!(var_u32(&mut cur), Some(9));
        assert_eq!(var_u32(&mut cur), Some(1));
        advance(&mut cur, 8).unwrap();
        let len = var_u32(&mut cur).unwrap() as usize;
        let rest = &out[cur.position() as usize..];
        assert_eq!(rest.len(), len);
        assert_eq!(&rest[..2], [0, 3]);
        let second = read_26_3(&rest[2..], 64);
        assert_eq!(second[1], 1);
        assert_eq!(second[3], 3);
    }
}
