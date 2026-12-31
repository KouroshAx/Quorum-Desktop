use tsclientlib::messages::s2c::InMessage;
use tsproto_packets::packets::{Direction, Flags, OutPacket, PacketType};

fn parse(msg: &str) -> Result<InMessage, String> {
    for ty in [PacketType::Command, PacketType::CommandLow] {
        let header = OutPacket::new_with_dir(Direction::S2C, Flags::empty(), ty);
        match InMessage::new(&header.header(), msg.as_bytes()) {
            Ok(m) => return Ok(m),
            Err(e) if e.to_string().contains("Wrong packet type") => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("no packet type matched".into())
}

fn main() {
    let init = r#"initserver virtualserver_name=TeamSpeak\s]I[\sServer virtualserver_welcomemessage=Welcome virtualserver_platform=Linux virtualserver_version=3.11.0\s[Build:\s1578903157] virtualserver_maxclients=32 virtualserver_created=1571572631 virtualserver_codec_encryption_mode=2 virtualserver_hostmessage virtualserver_hostmessage_mode=0 virtualserver_default_server_group=8 virtualserver_default_channel_group=8 virtualserver_hostbanner_url virtualserver_hostbanner_gfx_url virtualserver_hostbanner_gfx_interval=0 virtualserver_priority_speaker_dimm_modificator=-18.0000 virtualserver_id=1 virtualserver_hostbutton_tooltip virtualserver_hostbutton_url virtualserver_hostbutton_gfx_url virtualserver_name_phonetic virtualserver_ip=0.0.0.0,\s:: virtualserver_ask_for_privilegekey=0 virtualserver_hostbanner_mode=0 virtualserver_channel_temp_delete_delay_default=0 virtualserver_nickname client_nickname=TeamSpeakUser client_version=3.?.?\s[Build:\s5680278000] client_platform=Windows client_input_muted=0 client_output_muted=0 client_outputonly_muted=0 client_input_hardware=1 client_output_hardware=1 client_default_channel client_default_channel_password client_server_password client_meta_data client_version_sign=DX5NIYLvfJEUjuIbCidnoeozxIDRRkpq3I9vVMBmE9L2qnekOoBzSenkzsg2lC9CMv8K5hkEzhr2TYUYSwUXCg== client_security_hash client_key_offset=354 client_away=0 client_away_message client_nickname_phonetic client_default_token client_badges client_myteamspeak_id client_integrations client_active_integrations_info client_myteamspeak_avatar client_signed_badges acn=TeamSpeakUser aclid=2 pv=7 client_talk_power=75 client_needed_serverquery_view_power=75 virtualserver_icon_id=0"#;
    let init = match parse(init) { Ok(InMessage::InitServer(i)) => i, Ok(_) => panic!("not initserver"), Err(e) => panic!("{e}") };
    let key = tsproto_types::crypto::EccKeyPrivP256::create().to_pub();
    let mut book = tsclientlib::data::Connection::new(key, &init);

    let cases = [
        ("channel msg", r#"notifytextmessage targetmode=2 msg=hi invokerid=4 invokername=Splamy invokeruid=uA0U7t4PBxdJ5TLnarsOHQh4\/tY="#),
        ("server msg", r#"notifytextmessage targetmode=3 msg=hello\sall invokerid=4 invokername=Splamy invokeruid=uA0U7t4PBxdJ5TLnarsOHQh4\/tY="#),
        ("private msg", r#"notifytextmessage targetmode=1 target=2 msg=psst invokerid=4 invokername=Splamy invokeruid=uA0U7t4PBxdJ5TLnarsOHQh4\/tY="#),
        ("with timestamp", r#"notifytextmessage targetmode=2 msg=hi invokerid=4 invokername=Splamy invokeruid=abc timestamp=1700000000"#),
        ("ms timestamp (from your log)", r#"notifytextmessage targetmode=2 msg=hello invokerid=4 invokername=Splamy invokeruid=abc timestamp=1794091054778"#),
        ("poke", r#"notifyclientpoke invokerid=4 invokername=Splamy invokeruid=abc msg=wake\sup"#),
        ("poke with ms timestamp", r#"notifyclientpoke invokerid=4 invokername=Splamy invokeruid=abc msg=wake\sup timestamp=1794091054778"#),
        ("no uid", r#"notifytextmessage targetmode=2 msg=hi invokerid=4 invokername=Splamy"#),
    ];
    for (name, raw) in cases {
        match parse(raw) {
            Err(e) => println!("{name}: PARSE ERROR: {e}"),
            Ok(msg) => match book.handle_command(&msg) {
                Ok((events, handled)) => println!("{name}: handled={handled} events={events:?}"),
                Err(e) => println!("{name}: BOOK ERROR: {e}"),
            },
        }
    }
}
