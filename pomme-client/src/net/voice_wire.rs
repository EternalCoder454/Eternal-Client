//! Eternal: `voicechat:*` plugin messages from the server (Simple Voice
//! Chat), handed to `crate::voice`. Other custom payloads stay ignored.

use pomme_protocol::codec::{DecodeResult, Reader};

pub(super) fn handle_raw_voice_packet(packet_id: u32, payload: &[u8]) -> Option<DecodeResult<()>> {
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
        Ok(channel
            .starts_with("voicechat:")
            .then(|| (channel, data.to_vec())))
    })())
}
