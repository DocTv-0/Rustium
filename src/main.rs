mod nbtlib;
mod packetlib;
mod versions;
mod world;

use std::cmp::min;
use std::collections::{HashMap, HashSet};
use std::ops::Add;
use std::time::{Duration, Instant};
use packetlib::*;
use tokio::io::{Error, ErrorKind, Result};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use serde_json::json;
use nbtlib::{get_registries, get_tags};
use versions::Version;

macro_rules! timed {
    ($label:expr, $e:expr) => {{
        let t = Instant::now();
        let r = $e;
        eprintln!("{}: {:?}", $label, t.elapsed());
        r
    }};
}

pub enum ConnectionState {
    Handshaking,
    Status,
    Login,
    Configuration,
    Play
}

#[derive(Clone, Copy)]
pub struct ServerConfig {
    description: &'static str,
    version: Version,
    max_players: u16,
    verify_players: bool,
    hardcore: bool,
    render_distance: u8,
    simulation_distance: u8,
    dimensions: &'static [&'static str],
    is_debug: bool,
    is_flat: bool,
    reduced_debug_info: bool,
    enable_respawn_screen: bool,
    do_limited_crafting: bool,
    portal_cooldown: u16,
    sea_level: i16,
    enforces_secure_chat: bool,
}

pub struct Player {
    name: String,
    feet_position: Vector3,
    pitch: f32,
    yaw: f32,
    render_distance: u8,
    selected_hotbar_slot: u8,
}

impl Player {
    fn eye_position(&self) -> Vector3 {
        self.feet_position + Vector3::new(0.0, 1.62, 0.0)
    }

    fn chunk_position(&self) -> (i32, i32) {
        (
            (self.feet_position.x / 16.0).floor() as i32,
            (self.feet_position.z / 16.0).floor() as i32,
        )
    }
}

#[derive(Clone, Copy)]
struct Vector3 {
    x: f64,
    y: f64,
    z: f64,
}

impl Add for Vector3 {
    type Output = Vector3;

    fn add(self, rhs: Self) -> Self::Output {
        Vector3::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Vector3 {
    fn new(x: f64, y: f64, z: f64) -> Vector3 {
        Vector3 { x, y, z }
    }

    fn length(&self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    fn distance(&self, other: &Vector3) -> f64 {
        ((self.x - other.x).abs().powi(2) + (self.y - other.y).abs().powi(2) + (self.z - other.z).powi(2)).sqrt()
    }
}

async fn send_chunk(mut stream: &mut TcpStream, configuration_data: &HashMap<String, HashMap<String, Vec<u8>>>, chunk_x: i32, chunk_z: i32) -> Result<()> {
    let biome = world::biome_id(configuration_data, "minecraft:plains");

    let mut packet = Packet::new();
    world::encode_chunk(&mut packet, chunk_x, chunk_z, biome);
    packet.send(&mut stream).await?;

    Ok(())
}

async fn send_chunks(
    mut stream: &mut TcpStream,
    configuration_data: &HashMap<String, HashMap<String, Vec<u8>>>,
    player: &Player,
    seed: i64,
    render_distance: i32,
    sent_chunks: &mut HashSet<(i32, i32)>,
) -> Result<()> {
    // The client only reports its view distance in the Client Information
    // packet, which may not have arrived yet. Until then `render_distance` is 0.
    let radius = if player.render_distance == 0 {
        render_distance
    } else {
        min(render_distance, player.render_distance as i32)
    };

    let (player_chunk_x, player_chunk_z) = player.chunk_position();

    for chunk_x in (player_chunk_x - radius)..=(player_chunk_x + radius) {
        for chunk_z in (player_chunk_z - radius)..=(player_chunk_z + radius) {

            // Skip chunks the player can't see.
            let dx = chunk_x - player_chunk_x;
            let dz = chunk_z - player_chunk_z;

            if dx.pow(2) + dz.pow(2) > (radius + 1).pow(2) {
                continue;
            }

            // Skip chunks that are already sent.
            if sent_chunks.contains(&(chunk_x, chunk_z)) {
                continue;
            }

            if !world::is_generated(chunk_x, chunk_z) {
                world::generate(seed, chunk_x, chunk_z);
            } else {
                send_chunk(&mut stream, configuration_data, chunk_x, chunk_z).await?;
                sent_chunks.insert((chunk_x, chunk_z));
            }
        }
    }

    Ok(())
}

async fn send_set_center_chunk(mut stream: &mut TcpStream, chunk_x: i32, chunk_z: i32) -> Result<()> {
    let mut packet = Packet::new();
    packet.encode_varint(0x60);
    packet.encode_varint(chunk_x);
    packet.encode_varint(chunk_z);
    packet.send(&mut stream).await?;

    Ok(())
}

async fn send_set_chunk_cache_radius(mut stream: &mut TcpStream, radius: i32) -> Result<()> {
    let mut packet = Packet::new();
    packet.encode_varint(0x61);
    packet.encode_varint(radius);
    packet.send(&mut stream).await?;

    Ok(())
}

async fn send_keep_alive(mut stream: &mut TcpStream, id: i64) -> Result<()> {
    let mut packet = Packet::new();
    packet.encode_varint(0x2D);
    packet.encode_long(id);
    packet.send(&mut stream).await?;

    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {

    let server_options = ServerConfig {
        description: "§7A §4Rust §7Minecraft Server\n§aUranium §7made by §6DocTv",
        version: Version::Java26_3,
        max_players: 24,
        verify_players: false,
        hardcore: false,
        render_distance: 10,
        simulation_distance: 5,
        dimensions: &[
            "minecraft:overworld",
            "minecraft:nether",
            "minecraft:the_end",
        ],
        is_debug: false,
        is_flat: false,
        reduced_debug_info: false,
        enable_respawn_screen: true,
        do_limited_crafting: false,
        portal_cooldown: 0,
        sea_level: 63,
        enforces_secure_chat: false,
    };

    let mut players: Vec<Player> = Vec::new();

    let configuration_data = get_registries(server_options.version);
    let tags = get_tags(server_options.version);

    let listener = TcpListener::bind("127.0.0.1:25565").await?;

    loop {
        let (stream, addr) = listener.accept().await?;

        let data = configuration_data.clone();
        let tags = tags.clone();

        tokio::spawn(async move {
            if let Err(error) = handle_client(stream, server_options, &data, &tags).await {
                eprintln!("Error handling client {}: {}", addr, error);
            }
        });
    }
}

async fn handle_client(
    mut stream: TcpStream,
    config: ServerConfig,
    configuration_data: &HashMap<String, HashMap<String, Vec<u8>>>,
    tags: &HashMap<String, HashMap<String, Vec<i32>>>,
) -> Result<()> {
    let mut state = ConnectionState::Handshaking;
    let mut world_sent = false;
    let mut last_server_send = Instant::now();
    let mut next_keep_alive_id: i64 = 0;
    let mut player: Player = Player {
        name: "".to_string(),
        feet_position: Vector3::new(0.0, 0.0, 0.0),
        pitch: 0.0,
        yaw: 0.0,
        render_distance: 0,
        selected_hotbar_slot: 0,
    };
    let mut old_player_chunk_x = 0;
    let mut old_player_chunk_z = 0;

    let mut player_chunk_x = 0;
    let mut player_chunk_z = 0;

    let mut sent_chunks: HashSet<(i32, i32)> = HashSet::new();

    loop {
        match state {
            ConnectionState::Handshaking => {
                let _packet_length = read_varint(&mut stream).await?;

                let packet_id = read_varint(&mut stream).await?;

                if packet_id != 0 {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "Expected packet ID to be 0"
                    ));
                }

                let _protocol_version = read_varint(&mut stream).await?;

                let _server_address = read_string(&mut stream).await?;

                let _server_port = read_ushort(&mut stream).await?;

                match read_varint(&mut stream).await? {
                    1 => { state = ConnectionState::Status; },
                    2 | 3 => { state = ConnectionState::Login; },
                    _ => {
                        return Err(Error::new(
                            ErrorKind::InvalidData,
                            "Expected 1, 2 or 3"
                        ))
                    }
                }
            }

            ConnectionState::Status => {
                let _packet_length = read_varint(&mut stream).await?;

                match read_varint(&mut stream).await? {
                    0 => { // Status Request
                        let mut packet = Packet::new();

                        let status_json = json!({
                            "version": {
                                "name": config.version.version(),
                                "protocol": config.version.protocol(),
                            },
                            "players": {
                                "max": config.max_players,
                                "online": 0,
                                "sample": []
                            },
                            "description": {
                                "text": config.description
                            }
                        });

                        packet.encode_varint(0x00);

                        packet.encode_string(&status_json.to_string() as &str);

                        packet.send(&mut stream).await?;
                    }

                    1 => { // Ping Request
                        let timestamp = read_long(&mut stream).await?;

                        let mut packet = Packet::new();

                        packet.encode_varint(0x01);

                        packet.encode_long(timestamp);

                        packet.send(&mut stream).await?;

                        return Ok(())
                    }

                    _ => {
                        return Err(Error::new(
                            ErrorKind::InvalidData,
                            "Invalid request"
                        ))
                    }
                }
            }

            ConnectionState::Login => {
                let _packet_length = read_varint(&mut stream).await?;

                let packet_id = read_varint(&mut stream).await?;

                if packet_id != config.version.login_start_id() {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        format!("Invalid packet ID. Expected: {}, got: {}", config.version.login_start_id(), packet_id)
                    ))
                }

                let username = read_string(&mut stream).await?;

                println!("Player with the username {} joined.", username);

                player = Player {
                    name: username.clone(),
                    feet_position: Vector3::new(0.0, 0.0, 0.0),
                    pitch: 0.0,
                    yaw: 0.0,
                    render_distance: 0,
                    selected_hotbar_slot: 0
                };

                let uuid = read_uuid(&mut stream).await?;

                let mut packet = Packet::new();

                if config.verify_players {
                    todo!("Add player verification")
                } else {
                    packet.encode_varint(config.version.login_success_id());

                    packet.encode_uuid(uuid);

                    packet.encode_string(username.as_str());

                    // length of the properties array
                    packet.encode_varint(0);

                    packet.encode_uuid(uuid);
                }

                packet.send(&mut stream).await?;

                let _acknowledgment_length = read_varint(&mut stream).await?;

                let acknowledgment_id = read_varint(&mut stream).await?;

                if acknowledgment_id != 0x03 {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        format!("Invalid acknowledgment ID. Expected: {}, got: {}", 0x03, acknowledgment_id)
                    ))
                }

                state = ConnectionState::Configuration;
            }

            ConnectionState::Configuration => {
                let mut packet = Packet::new();

                packet.encode_varint(0x01);

                packet.encode_string("minecraft:brand");

                packet.encode_string("uranium");

                packet.send(&mut stream).await?;

                for (key, value) in configuration_data {
                    let mut packet = Packet::new();

                    packet.encode_varint(0x07);

                    packet.encode_string(key);

                    packet.encode_varint(value.len());

                    // The order of entries defines their numeric IDs, which tags
                    // refer to, so it must match the order used when building tags.
                    let mut entries: Vec<_> = value.iter().collect();
                    entries.sort_by(|a, b| a.0.cmp(b.0));

                    for (entry_key, entry_value) in entries {
                        packet.encode_string(entry_key);

                        // Prefixed Optional NBT: present
                        packet.push(1);

                        packet.extend_from_slice(entry_value);
                    }

                    packet.send(&mut stream).await?;
                }

                // Update Tags (0x0E)
                let mut packet = Packet::new();

                packet.encode_varint(0x0E);
                packet.encode_varint(tags.len());

                for (registry_key, registry_tags) in tags {
                    packet.encode_string(registry_key);
                    packet.encode_varint(registry_tags.len());

                    for (tag_key, entry_ids) in registry_tags {
                        packet.encode_string(tag_key);
                        packet.encode_varint(entry_ids.len());

                        for id in entry_ids {
                            packet.encode_varint(*id);
                        }
                    }
                }

                packet.send(&mut stream).await?;

                // Finish configuration

                let mut packet = Packet::new();

                packet.encode_varint(0x03);

                packet.send(&mut stream).await?;

                // Acknowledge finish configuration

                let _acknowledgment_length = read_varint(&mut stream).await?;

                let acknowledgment_id = read_varint(&mut stream).await?;

                if acknowledgment_id != 0x02 {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        format!("Invalid acknowledgment ID. Expected: {}, got: {}", 0x02, acknowledgment_id)
                    ))
                }

                state = ConnectionState::Play;
            }

            ConnectionState::Play => {
                if !world_sent {
                    // Login

                    let mut packet = Packet::new();

                    packet.encode_varint(0x32);

                    // player uuid
                    packet.encode_int(1);

                    packet.encode_bool(config.hardcore);

                    packet.encode_prefixed_array(config.dimensions);

                    packet.encode_varint(config.max_players);
                    packet.encode_varint(config.render_distance);
                    packet.encode_varint(config.simulation_distance);

                    packet.encode_bool(config.reduced_debug_info);
                    packet.encode_bool(config.enable_respawn_screen);
                    packet.encode_bool(config.do_limited_crafting);


                    // current dimension: 0 - overworld
                    packet.encode_varint(0);

                    packet.encode_string(config.dimensions[0]);

                    // first 8 bytes of a hashed world seed
                    packet.encode_long(0);

                    // gamemode as a VarInt Enum:
                    // 0 = survival, 1 = creative, 2 = adventure, 3 = spectator
                    packet.encode_varint(1);

                    // previous gamemode: VarInt, 0 = undefined
                    // (other values are the game mode ID + 1)
                    packet.encode_varint(0);

                    packet.encode_bool(config.is_debug);

                    packet.encode_bool(config.is_flat);

                    // has death location: no
                    packet.encode_bool(false);

                    packet.encode_varint(config.portal_cooldown);
                    packet.encode_varint(config.sea_level);

                    packet.encode_bool(config.verify_players);
                    packet.encode_bool(config.enforces_secure_chat);

                    packet.send(&mut stream).await?;

                    // The client sends its info right after joining. Read it so
                    // the first chunk batch already respects its view distance.
                    let payload = read_packet(&mut stream).await?;
                    let mut body = payload.as_slice();

                    if read_varint(&mut body).await? == 0x0E {
                        let _locale = read_string(&mut body).await?;
                        player.render_distance = read_byte(&mut body).await?;
                    }

                    send_set_center_chunk(&mut stream, player_chunk_x, player_chunk_z).await?;
                    send_set_chunk_cache_radius(&mut stream, config.render_distance as i32).await?;

                    let mut packet = Packet::new();
                    packet.encode_varint(0x27);
                    packet.encode_byte(13);
                    packet.encode_float(0.0);
                    packet.send(&mut stream).await?;

                    send_chunks(
                        &mut stream,
                        configuration_data,
                        &player,
                        0,
                        config.render_distance as i32,
                        &mut sent_chunks,
                    )
                    .await?;

                    last_server_send = Instant::now();
                    world_sent = true;
                } else {
                    // Keep the client's 30-second read timeout from firing when
                    // the server has had nothing to send for 20 seconds.
                    let keep_alive_delay = Duration::from_secs(20);
                    let idle = last_server_send.elapsed();

                    if idle >= keep_alive_delay {
                        send_keep_alive(&mut stream, next_keep_alive_id).await?;
                        next_keep_alive_id = next_keep_alive_id.wrapping_add(1);
                        last_server_send = Instant::now();
                        continue;
                    }

                    // Wait for data without consuming a partial packet, so the
                    // timeout can never cancel `read_packet` halfway through.
                    match timeout(keep_alive_delay - idle, stream.readable()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => return Err(error),
                        Err(_) => {
                            send_keep_alive(&mut stream, next_keep_alive_id).await?;
                            next_keep_alive_id = next_keep_alive_id.wrapping_add(1);
                            last_server_send = Instant::now();
                            continue;
                        }
                    }

                    // Read the entire packet payload once. Everything below parses
                    // from this buffer instead of the socket, so a packet we do not
                    // recognize is already fully consumed and simply gets dropped.
                    let payload = read_packet(&mut stream).await?;
                    let mut body = payload.as_slice();

                    let packet_id = read_varint(&mut body).await?;

                    match packet_id {
                        0x0D => {}, // Client Tick End
                        0x0E => { // Client Information
                            let _locale = read_string(&mut body).await?;
                            player.render_distance = read_byte(&mut body).await?;
                        },
                        0x0F => {
                            let _transaction_id = read_varint(&mut body).await?;
                            let text = read_string(&mut body).await?;

                            println!("Text: {}", text);
                        },
                        0x10 => {},
                        0x1C => {}, // Keep Alive (response to ours)
                        0x1E => {
                            player.feet_position.x = read_double(&mut body).await?;
                            player.feet_position.y = read_double(&mut body).await?;
                            player.feet_position.z = read_double(&mut body).await?;

                            let _flags = read_byte(&mut body).await?;
                        },
                        0x1F => {
                            player.feet_position.x = read_double(&mut body).await?;
                            player.feet_position.y = read_double(&mut body).await?;
                            player.feet_position.z = read_double(&mut body).await?;
                            player.pitch = read_float(&mut body).await?;
                            player.yaw = read_float(&mut body).await?;
                            let _flags = read_byte(&mut body).await?;
                        },
                        0x20 => {
                            player.pitch = read_float(&mut body).await?;
                            player.yaw = read_float(&mut body).await?;
                            let _flags = read_byte(&mut body).await?;
                        },
                        0x28 => {
                            let _flags = read_byte(&mut body).await?;
                        },
                        0x2B => {
                            let _flags = read_byte(&mut body).await?;
                        },
                        0x2C => {}, // Player Loaded
                        0x2E => {}, // Punch
                        0x36 => { // Set Held Item
                            let slot = read_short(&mut body).await?;
                            if !(0..=8).contains(&slot) {
                                return Err(Error::new(
                                    ErrorKind::InvalidData,
                                    format!("Invalid slot: expected: 0 - 8, got: {}", slot)
                                ))
                            }
                            player.selected_hotbar_slot = slot as u8;
                        },
                        _ => println!(
                            "Unknown packet ID: {:x} ({} bytes discarded)",
                            packet_id,
                            payload.len()
                        ),
                    }


                    // Send Chunks

                    (player_chunk_x, player_chunk_z) = player.chunk_position();

                    if (old_player_chunk_x, old_player_chunk_z) != (player_chunk_x, player_chunk_z) {
                        send_set_center_chunk(&mut stream, player_chunk_x, player_chunk_z).await?;

                        send_chunks(
                            &mut stream,
                            configuration_data,
                            &player,
                            0,
                            config.render_distance as i32,
                            &mut sent_chunks,
                        ).await?;

                        last_server_send = Instant::now();
                        old_player_chunk_x = player_chunk_x;
                        old_player_chunk_z = player_chunk_z;
                    }


                }
            }
        }
    }
}