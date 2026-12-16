//! Eternal: `ClientboundMapItemDataPacket`, ported from its `STREAM_CODEC`:
//! a map's id, scale and lock, then its decorations and a patch of new
//! colours, each optional.

use crossbeam_channel::Sender;
use eternal_game::world::map::{MapDecoration, MapPatch, MapUpdate};
use pomme_protocol::codec::{DecodeResult, Reader};

use super::NetworkEvent;
use super::handler::send_ordered;

pub fn handle_raw_map_packet(
    packet_id: u32,
    payload: &[u8],
    event_tx: &Sender<NetworkEvent>,
) -> Option<DecodeResult<()>> {
    Some(
        super::read_raw_packet(packet_id, payload, read_map_event)?.map(|event| {
            send_ordered(event_tx, event);
        }),
    )
}

fn read_map_event(name: &str, r: &mut Reader) -> Option<DecodeResult<NetworkEvent>> {
    (name == "map_item_data").then(|| read_map_update(r).map(NetworkEvent::MapItemData))
}

fn read_map_update(r: &mut Reader) -> DecodeResult<MapUpdate> {
    Ok(MapUpdate {
        // `MapId.STREAM_CODEC`.
        id: r.var_i32()?,
        scale: r.i8()?,
        locked: r.bool()?,
        decorations: r.optional(|r| r.list(usize::MAX, read_decoration))?,
        patch: read_patch(r)?,
    })
}

/// `MapDecoration.STREAM_CODEC`.
fn read_decoration(r: &mut Reader) -> DecodeResult<MapDecoration> {
    Ok(MapDecoration {
        kind: r.varint()?,
        x: r.i8()?,
        y: r.i8()?,
        rot: r.i8()?,
        // `ComponentSerialization.OPTIONAL_STREAM_CODEC`.
        name: r.optional(|r| Ok(r.nbt()?.into()))?,
    })
}

/// `MapPatch.STREAM_CODEC`: no patch when its width is 0.
fn read_patch(r: &mut Reader) -> DecodeResult<Option<MapPatch>> {
    let width = r.u8()?;
    if width == 0 {
        return Ok(None);
    }
    let height = r.u8()?;
    let start_x = r.u8()?;
    let start_y = r.u8()?;
    let colors = r.byte_array(usize::MAX)?.to_vec();
    Ok(Some(MapPatch {
        start_x,
        start_y,
        width,
        height,
        colors,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_map_with_a_marker_and_a_patch() {
        let mut bytes = vec![
            42, // id
            2,  // scale
            1,  // locked
            1,  // decorations present
            1,  // one
            0,  // player
            0xf6, 20, 8, // x -10, y 20, rot 8
            0, // no name
            2, 1, 5, 6, // patch 2x1 at (5, 6)
            2, 0x1c, 0x1d,
        ];
        let mut r = Reader::new(&bytes);
        let update = read_map_update(&mut r).unwrap();
        r.ensure_eof().unwrap();
        assert_eq!(update.id, 42);
        assert_eq!(update.scale, 2);
        assert!(update.locked);
        assert_eq!(
            update.decorations,
            Some(vec![MapDecoration {
                kind: 0,
                x: -10,
                y: 20,
                rot: 8,
                name: None,
            }])
        );
        assert_eq!(
            update.patch,
            Some(MapPatch {
                start_x: 5,
                start_y: 6,
                width: 2,
                height: 1,
                colors: vec![0x1c, 0x1d],
            })
        );

        // No decorations, no patch.
        bytes = vec![3, 0, 0, 0, 0];
        let mut r = Reader::new(&bytes);
        let update = read_map_update(&mut r).unwrap();
        r.ensure_eof().unwrap();
        assert_eq!((update.decorations, update.patch), (None, None));
    }
}
