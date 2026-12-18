//! Eternal: voice chat's plugin messages from the server (Simple Voice
//! Chat's `voicechat:*`, Plasmo's `plasmo:voice/v2`) and the channels the
//! server announces (`minecraft:register`), handed to `crate::voice`. Other
//! custom payloads stay ignored.

use pomme_protocol::codec::{DecodeResult, Reader};

pub fn handle_raw_voice_packet(packet_id: u32, payload: &[u8]) -> Option<DecodeResult<()>> {
    Some(
        super::read_raw_packet(packet_id, payload, read)?.map(|message| {
            if let Some((channel, data)) = message {
                crate::voice::push_message(&channel, &data);
            }
        }),
    )
}

/// A plugin message: its channel and payload.
type Payload = (String, Vec<u8>);

fn read(name: &str, r: &mut Reader) -> Option<DecodeResult<Option<Payload>>> {
    if name != "custom_payload" {
        return None;
    }
    Some((|| {
        let channel = r.identifier()?.to_owned();
        let rest = r.remaining();
        let data = r.bytes(rest)?;
        let wanted = channel.starts_with("voicechat:")
            || channel == pomme_voice::plasmo::tcp::CHANNEL
            || channel == "minecraft:register";
        Ok(wanted.then(|| (channel, data.to_vec())))
    })())
}

/// Eternal: a configuration-phase frame's `minecraft:register`: Fabric and
/// Paper announce their channels there as well as in play.
pub fn note_config_frame(frame: &[u8]) {
    let mut r = Reader::new(frame);
    let Ok(id) = r.varint() else { return };
    let name = pomme_protocol::PacketTable::native().name_of(
        pomme_protocol::Phase::Configuration,
        pomme_protocol::Direction::Clientbound,
        id,
    );
    if name != Some("custom_payload") {
        return;
    }
    if let Ok(channel) = r.identifier()
        && channel == "minecraft:register"
    {
        let rest = r.remaining();
        if let Ok(data) = r.bytes(rest) {
            crate::voice::note_announced(data);
        }
    }
}
