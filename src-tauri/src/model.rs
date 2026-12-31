//! Plain data sent to the UI. Everything is camelCase JSON.

use serde::{Deserialize, Serialize};
use tsclientlib::data;
use tsclientlib::{ChannelType, ClientType, GroupType};

/// One line of the server history: who joined, left, switched channel, was kicked or banned.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: u64,
    pub ts: u64,
    /// join, leave, timeout, server-stop, switch, moved, kick-channel, kick-server, ban
    pub kind: String,
    pub client_id: u16,
    pub name: String,
    pub uid: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    /// Who did it (kicker, banner, or the person who moved them).
    pub by: Option<String>,
    pub reason: Option<String>,
    /// Ban length in seconds; 0 means permanent.
    pub ban_secs: Option<u64>,
    /// It happened to us.
    pub own: bool,
    /// It happened in, or to someone in, our channel.
    pub mine: bool,
}

/// One entry of a channel's file area, as shown by the file browser.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Unix seconds; `None` when the server leaves it out.
    pub modified: Option<i64>,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub id: u64,
    pub parent: u64,
    pub order: u64,
    pub name: String,
    pub topic: Option<String>,
    pub has_password: bool,
    pub is_default: bool,
    pub description: Option<String>,
    pub permanent: bool,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub id: u16,
    pub channel: u64,
    pub name: String,
    pub input_muted: bool,
    pub output_muted: bool,
    pub away: Option<String>,
    pub recording: bool,
    pub db_id: u64,
    pub uid: Option<String>,
    pub server_groups: Vec<u64>,
    pub talk_power: i32,
    pub priority_speaker: bool,
    pub description: String,
    /// Round-trip time to the server, when the server has told us.
    pub ping_ms: Option<u32>,
    /// Seconds this user had been connected when the server last told us.
    pub connected_secs: Option<u64>,
    /// Packet loss from the server to this client, in percent.
    pub loss_in: Option<f32>,
    /// Packet loss from this client to the server, in percent.
    pub loss_out: Option<f32>,
    /// This client's address as the server sees it. Only present with the right permission.
    pub ip: Option<String>,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct GroupInfo {
    pub id: u64,
    pub name: String,
    pub sort_id: i32,
    pub icon: u32,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub server_name: String,
    pub own_id: u16,
    pub own_channel: u64,
    pub channels: Vec<ChannelInfo>,
    pub clients: Vec<ClientInfo>,
    pub server_groups: Vec<GroupInfo>,
}

pub fn snapshot(st: &data::Connection) -> Snapshot {
    let channels = st
        .channels
        .values()
        .map(|c| ChannelInfo {
            id: c.id.0,
            parent: c.parent.0,
            order: c.order.0,
            name: c.name.clone(),
            topic: c.topic.clone(),
            has_password: c.has_password.unwrap_or(false),
            is_default: c.is_default.unwrap_or(false),
            description: c.optional_data.as_ref().map(|o| o.description.clone()),
            permanent: matches!(c.channel_type, ChannelType::Permanent),
        })
        .collect();

    // Server-query clients are bots/admin sessions; people never want them in the tree.
    let clients: Vec<ClientInfo> = st
        .clients
        .values()
        .filter(|c| !matches!(c.client_type, ClientType::Query { .. }))
        .map(|c| ClientInfo {
            id: c.id.0,
            channel: c.channel.0,
            name: c.name.clone(),
            input_muted: c.input_muted,
            output_muted: c.output_muted,
            away: c.away_message.clone(),
            recording: c.is_recording,
            db_id: c.database_id.0,
            uid: c.uid.as_ref().map(|u| u.to_string()),
            server_groups: c.server_groups.iter().map(|g| g.0).collect(),
            talk_power: c.talk_power,
            priority_speaker: c.is_priority_speaker,
            description: c.description.clone(),
            ping_ms: c.connection_data.as_ref().and_then(|d| d.ping).map(|p| p.whole_milliseconds().max(0) as u32),
            connected_secs: c.connection_data.as_ref().and_then(|d| d.connected_time).map(|t| t.whole_seconds().max(0) as u64),
            loss_in: c.connection_data.as_ref().and_then(|d| d.server_to_client_packetloss_total).map(|v| (v * 100.0).clamp(0.0, 100.0)),
            loss_out: c.connection_data.as_ref().map(|d| (d.client_to_server_packetloss_total * 100.0).clamp(0.0, 100.0)),
            ip: c.connection_data.as_ref().and_then(|d| d.client_address).map(|a| a.ip().to_string()),
        })
        .collect();

    let own_channel = st.clients.get(&st.own_client).map(|c| c.channel.0).unwrap_or(0);

    let mut server_groups: Vec<GroupInfo> = st
        .server_groups
        .values()
        .filter(|g| matches!(g.group_type, GroupType::Regular))
        .map(|g| GroupInfo { id: g.id.0, name: g.name.clone(), sort_id: g.sort_id, icon: g.icon.0 })
        .collect();
    server_groups.sort_by(|a, b| a.sort_id.cmp(&b.sort_id).then(a.name.cmp(&b.name)));

    Snapshot {
        server_name: st.server.name.clone(),
        own_id: st.own_client.0,
        own_channel,
        channels,
        clients,
        server_groups,
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub ts: u64,
    /// "server" | "channel" | "private" | "poke"
    pub scope: &'static str,
    pub from_id: u16,
    pub from_name: String,
    /// The other side of a private conversation.
    pub peer_id: Option<u16>,
    pub text: String,
    pub own: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConnectParams {
    pub address: String,
    pub nickname: String,
    pub server_password: Option<String>,
    pub channel: Option<String>,
    pub channel_password: Option<String>,
    /// Name of the identity to use; defaults to "default".
    pub identity: Option<String>,
    /// Send the (query-style) event registration after joining. Off by default is untested; see Diagnostics.
    pub register_events: Option<bool>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatTarget {
    Server,
    Channel,
    Client { id: u16 },
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSettings {
    /// "ptt" | "vad" | "always"
    pub mode: String,
    /// 0.0 - 1.0, compared against microphone RMS.
    pub vad_threshold: f32,
    pub input_gain: f32,
    pub output_gain: f32,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NewChannel {
    pub name: String,
    pub parent: u64,
    pub topic: Option<String>,
    pub description: Option<String>,
    pub password: Option<String>,
    pub permanent: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EditChannel {
    pub id: u64,
    pub name: Option<String>,
    pub topic: Option<String>,
    pub description: Option<String>,
    /// Some("") removes the password, Some(x) sets it, None leaves it alone.
    pub password: Option<String>,
    pub is_default: Option<bool>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Processing {
    pub noise_suppression: bool,
    pub auto_gain: bool,
    pub echo_cancellation: bool,
}
