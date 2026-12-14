//! Eternal: voice chat for the integrated server. Speaks Simple Voice Chat's
//! protocol (`pomme-voice`), so the client's voice chat, and any friend who
//! joins an opened-to-LAN world, can talk to nearby players in the world.
//!
//! The UDP port is chosen by the system and told to each client in its
//! `voicechat:secret` answer; the voice host is left empty so a guest uses
//! the address it joined by (and the host's own client, this machine).

use std::net::SocketAddr;
use std::sync::Arc;

use pomme_voice::opus::Codec;
use pomme_voice::proto::{self, channel};
use pomme_voice::server::{Config, Locator, VoiceServer};
use pomme_voice::uuid::Uuid;
use steel_core::entity::Entity as _;
use steel_core::eternal_voice::{self, PayloadHandler};
use steel_core::player::Player;
use steel_core::server::Server;

struct World(Arc<Server>);

impl World {
    fn find(&self, id: Uuid) -> Option<Arc<Player>> {
        self.0
            .get_players()
            .into_iter()
            .find(|p| p.gameprofile.id() == id)
    }
}

impl Locator for World {
    fn distance(&self, from: Uuid, to: Uuid) -> Option<f64> {
        let (a, b) = (self.find(from)?, self.find(to)?);
        if a.get_world().key != b.get_world().key {
            return None;
        }
        Some(a.position().distance(b.position()))
    }
}

struct Handler(Arc<VoiceServer>);

impl PayloadHandler for Handler {
    fn handle(&self, player: &Player, chan: &str, data: &[u8]) {
        let id = player.gameprofile.id();
        match chan {
            channel::REQUEST_SECRET => {
                // Only the one compatibility version is spoken.
                if proto::decode_request_secret(data) == Ok(proto::COMPATIBILITY_VERSION) {
                    let secret = self.0.register(id);
                    eternal_voice::send(player, channel::SECRET, secret.encode());
                }
            }
            channel::UPDATE_STATE => {
                if let Ok(disabled) = proto::decode_update_state(data) {
                    self.0.set_disabled(id, disabled);
                }
            }
            _ => {}
        }
    }
}

/// Starts the voice server for `server`; the handle stops it.
pub(crate) fn start(server: Arc<Server>) -> Option<Arc<VoiceServer>> {
    let config = Config {
        codec: Codec::Voip,
        ..Config::default()
    };
    let bind = SocketAddr::from(([0, 0, 0, 0], 0));
    match VoiceServer::start(config, Arc::new(World(server)), bind) {
        Ok(voice) => {
            tracing::info!("voice chat host on UDP port {}", voice.port());
            eternal_voice::set_handler(Some(Box::new(Handler(Arc::clone(&voice)))));
            Some(voice)
        }
        Err(e) => {
            tracing::warn!("voice chat host unavailable: {e}");
            None
        }
    }
}

/// Stops the voice server and forgets its handler.
pub(crate) fn stop(voice: &VoiceServer) {
    eternal_voice::set_handler(None);
    voice.shutdown();
}
