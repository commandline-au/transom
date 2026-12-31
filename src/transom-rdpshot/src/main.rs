//! transom-rdpshot HOST:PORT USER PASSWORD [X Y]: connects to an RDP server
//! as a client would (TLS, the name and password sent at sign-in), takes
//! the picture for a few seconds and prints what it shows: its size, how
//! many colours, and the colour at X Y. For tests of Transom's remote
//! desktop. A name and password of "" connect without them, as Windows'
//! client does unless they are saved (the server's sign-in screen shows).
//!
//! Options, after those: `--size WxH` (1280x800), and `--do STEPS`, what to
//! do once the picture has come: steps with a newline between them, `click X Y`,
//! `right X Y`, `move X Y`, `type TEXT` (a US keyboard's keys, Shift too),
//! `key CODE` (a PC scan code in hex, e0 before it for an extended one:
//! e05b is the Windows key), `hold CODE`, `let CODE`, `wait SECONDS`.
//! TRANSOM_RDPSHOT_PNG=file keeps the picture (adapted from IronRDP's screenshot example, MIT/Apache-2.0).

use anyhow::Context as _;
use ironrdp::connector::{self, ConnectionResult, Credentials};
use ironrdp::pdu::gcc::KeyboardType;
use ironrdp::pdu::input::fast_path::{FastPathInputEvent, KeyboardFlags};
use ironrdp::pdu::input::mouse::{MousePdu, PointerFlags};
use ironrdp::pdu::rdp::capability_sets::MajorPlatformType;
use ironrdp::pdu::rdp::client_info::{PerformanceFlags, TimezoneInfo};
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{ActiveStageBuilder, ActiveStageOutput};
use std::io::Write as _;
use std::net::TcpStream;
use std::time::{Duration, Instant};
use tokio_rustls::rustls;

type Upgraded = ironrdp_blocking::Framed<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>;

/// No Kerberos here: the network client is never used (no CredSSP).
struct NoNetwork;
impl sspi::network_client::NetworkClient for NoNetwork {
    fn send(&self, _request: &sspi::generator::NetworkRequest) -> sspi::Result<Vec<u8>> {
        Err(sspi::Error::new(sspi::ErrorKind::NoAuthenticatingAuthority, "no network client"))
    }
}

fn config(user: &str, pass: &str, (width, height): (u16, u16)) -> connector::Config {
    connector::Config {
        credentials: Credentials::UsernamePassword { username: user.into(), password: pass.into() },
        domain: None,
        enable_tls: true,
        enable_credssp: false,
        keyboard_type: KeyboardType::IbmEnhanced,
        keyboard_subtype: 0,
        keyboard_layout: 0,
        keyboard_functional_keys_count: 12,
        ime_file_name: String::new(),
        dig_product_id: String::new(),
        desktop_size: connector::DesktopSize { width, height },
        // RemoteFX only: the workspace build gives IronRDP's PDUs QOI (the
        // server crate asks for it), which this client can't decode; built by
        // itself it doesn't know them.
        bitmap: Some(connector::BitmapConfig {
            lossy_compression: false,
            color_depth: 32,
            codecs: ironrdp::pdu::rdp::capability_sets::client_codecs_capabilities(&["qoi:off", "qoiz:off"])
                .or_else(|_| ironrdp::pdu::rdp::capability_sets::client_codecs_capabilities(&[]))
                .expect("codecs"),
        }),
        client_build: 0,
        client_name: "transom-rdpshot".into(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".into(),
        platform: MajorPlatformType::UNIX,
        enable_server_pointer: false,
        request_data: None,
        autologon: !pass.is_empty(),
        enable_audio_playback: false,
        compression_type: None,
        pointer_software_rendering: true,
        multitransport_flags: None,
        performance_flags: PerformanceFlags::default(),
        desktop_scale_factor: 0,
        hardware_id: None,
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        alternate_shell: String::new(),
        work_dir: String::new(),
    }
}

fn connect(addr: &str, user: &str, pass: &str, size: (u16, u16)) -> anyhow::Result<(ConnectionResult, Upgraded)> {
    let tcp = TcpStream::connect(addr).context("TCP connect")?;
    tcp.set_read_timeout(Some(Duration::from_secs(3)))?;
    let client_addr = tcp.local_addr()?;
    let mut framed = ironrdp_blocking::Framed::new(tcp);
    let mut connector = connector::ClientConnector::new(config(user, pass, size), client_addr);
    let should_upgrade = ironrdp_blocking::connect_begin(&mut framed, &mut connector).context("begin connection")?;
    let stream = framed.into_inner_no_leftover();
    let mut tls_config = rustls::client::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(std::sync::Arc::new(danger::NoCertificateVerification))
        .with_no_client_auth();
    tls_config.resumption = rustls::client::Resumption::disabled();
    let host = addr.rsplit_once(':').map_or(addr, |(h, _)| h).to_string();
    let server_name = rustls::pki_types::ServerName::try_from(host.clone())?;
    let mut tls = rustls::StreamOwned::new(rustls::ClientConnection::new(std::sync::Arc::new(tls_config), server_name)?, stream);
    tls.flush()?;
    let cert = tls.conn.peer_certificates().and_then(|c| c.first()).context("no server certificate")?;
    let key = {
        use x509_cert::der::Decode as _;
        let c = x509_cert::Certificate::from_der(cert)?;
        c.tbs_certificate.subject_public_key_info.subject_public_key.as_bytes().context("bad public key")?.to_owned()
    };
    let upgraded = ironrdp_blocking::mark_as_upgraded(should_upgrade, &mut connector);
    let mut upgraded_framed = ironrdp_blocking::Framed::new(tls);
    let result = ironrdp_blocking::connect_finalize(upgraded, connector, &mut upgraded_framed, &mut NoNetwork, host.into(), key, None).context("finalize connection")?;
    Ok((result, upgraded_framed))
}

/// A scan code as `key` takes it: the event's flags and code.
fn scan(code: &str) -> anyhow::Result<(KeyboardFlags, u8)> {
    let n = u16::from_str_radix(code, 16).with_context(|| format!("'{code}' isn't a scan code"))?;
    Ok((if n >> 8 == 0xe0 { KeyboardFlags::EXTENDED } else { KeyboardFlags::empty() }, n as u8))
}

/// The key of a US keyboard that types this, and whether with Shift.
fn us_key(c: char) -> Option<(u8, bool)> {
    const ROWS: [(u8, &str, &str); 4] = [(0x02, "1234567890-=", "!@#$%^&*()_+"), (0x10, "qwertyuiop[]", "QWERTYUIOP{}"), (0x1e, "asdfghjkl;'`", "ASDFGHJKL:\"~"), (0x2b, "\\zxcvbnm,./", "|ZXCVBNM<>?")];
    match c {
        ' ' => return Some((0x39, false)),
        '\t' => return Some((0x0f, false)),
        _ => {}
    }
    ROWS.iter().find_map(|(first, plain, shifted)| {
        let at = |row: &str| row.chars().position(|k| k == c).map(|i| first + i as u8);
        at(plain).map(|k| (k, false)).or_else(|| at(shifted).map(|k| (k, true)))
    })
}

/// One of --do's steps as the events to send (none: a wait).
fn step(line: &str) -> anyhow::Result<(Vec<FastPathInputEvent>, Duration)> {
    let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
    let key = |flags: KeyboardFlags, code: u8, down: bool| FastPathInputEvent::KeyboardEvent(if down { flags } else { flags | KeyboardFlags::RELEASE }, code);
    let mouse = |flags: PointerFlags| -> anyhow::Result<FastPathInputEvent> {
        let (x, y) = rest.split_once(' ').context("X Y")?;
        Ok(FastPathInputEvent::MouseEvent(MousePdu { flags, number_of_wheel_rotation_units: 0, x_position: x.parse()?, y_position: y.parse()? }))
    };
    let click = |b: PointerFlags| Ok::<_, anyhow::Error>(vec![mouse(PointerFlags::MOVE)?, mouse(b | PointerFlags::DOWN)?, mouse(b)?]);
    let events = match what {
        "click" => click(PointerFlags::LEFT_BUTTON)?,
        "right" => click(PointerFlags::RIGHT_BUTTON)?,
        "move" => vec![mouse(PointerFlags::MOVE)?],
        "key" => scan(rest).map(|(f, k)| vec![key(f, k, true), key(f, k, false)])?,
        "hold" => scan(rest).map(|(f, k)| vec![key(f, k, true)])?,
        "let" => scan(rest).map(|(f, k)| vec![key(f, k, false)])?,
        "type" => {
            let mut all = Vec::new();
            let none = KeyboardFlags::empty();
            for c in rest.chars() {
                let (k, shift) = us_key(c).with_context(|| format!("no key types '{c}'"))?;
                if shift {
                    all.push(key(none, 0x2a, true));
                }
                all.extend([key(none, k, true), key(none, k, false)]);
                if shift {
                    all.push(key(none, 0x2a, false));
                }
            }
            all
        }
        "wait" => return Ok((Vec::new(), Duration::from_secs_f64(rest.parse()?))),
        _ => anyhow::bail!("unknown step '{line}'"),
    };
    Ok((events, Duration::from_millis(300)))
}

fn main() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().collect();
    let mut option = |name: &str| args.iter().position(|a| a == name).filter(|i| i + 1 < args.len()).map(|i| args.drain(i..i + 2).next_back().unwrap_or_default());
    let size = match option("--size") {
        Some(s) => s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).context("--size WxH")?,
        None => (1280, 800),
    };
    let mut steps: std::collections::VecDeque<_> = option("--do").unwrap_or_default().lines().map(step).collect::<Result<_, _>>()?;
    if args.len() < 4 {
        anyhow::bail!("usage: transom-rdpshot HOST:PORT USER PASSWORD [X Y] [--size WxH] [--do STEPS]");
    }
    let (result, mut framed) = connect(&args[1], &args[2], &args[3], size)?;
    let (w, h) = (result.desktop_size.width, result.desktop_size.height);
    let mut image = DecodedImage::new(ironrdp::graphics::image_processing::PixelFormat::RgbA32, w, h);
    let mut stage = ActiveStageBuilder {
        static_channels: result.static_channels,
        user_channel_id: result.user_channel_id,
        io_channel_id: result.io_channel_id,
        message_channel_id: result.message_channel_id,
        share_id: result.share_id,
        compression_type: result.compression_type,
        enable_server_pointer: result.enable_server_pointer,
        pointer_software_rendering: result.pointer_software_rendering,
    }
    .build();
    let mut updates = 0u32;
    // Short waits from here on: the steps are sent between what arrives.
    framed.get_inner_mut().0.sock.set_read_timeout(Some(Duration::from_millis(100)))?;
    let mut until = Instant::now() + Duration::from_secs(8);
    let mut quiet = Instant::now();
    let mut next = Instant::now() + Duration::from_secs(3);
    'outer: while Instant::now() < until {
        if updates > 0 && Instant::now() >= next {
            if let Some((events, pause)) = steps.pop_front() {
                // One at a time, as a person's come.
                for e in events {
                    for out in stage.process_fastpath_input(&mut image, &[e])? {
                        if let ActiveStageOutput::ResponseFrame(frame) = out {
                            framed.write_all(&frame)?;
                        }
                    }
                }
                next = Instant::now() + pause;
                quiet = next;
                until = next + Duration::from_secs(8);
            }
        }
        let (action, payload) = match framed.read_pdu() {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                if updates > 0 && steps.is_empty() && Instant::now() > quiet + Duration::from_secs(3) {
                    break;
                }
                continue;
            }
            Err(e) => return Err(anyhow::Error::new(e).context("reading")),
        };
        for out in stage.process(&mut image, action, &payload)? {
            match out {
                ActiveStageOutput::ResponseFrame(frame) => framed.write_all(&frame)?,
                ActiveStageOutput::GraphicsUpdate(_) => {
                    updates += 1;
                    quiet = Instant::now();
                }
                ActiveStageOutput::Terminate(why) => {
                    println!("RDP-ENDED {}", why.description());
                    break 'outer;
                }
                // (Not followed here: a server that keeps to the size asked
                // for has no need of it.)
                ActiveStageOutput::DeactivateAll => anyhow::bail!("the server changed the size"),
                _ => {}
            }
        }
    }
    let data = image.data();
    let px = |x: usize, y: usize| {
        let i = (y * usize::from(w) + x) * 4;
        (data[i], data[i + 1], data[i + 2])
    };
    let mut colours = std::collections::HashSet::new();
    for y in (0..usize::from(h)).step_by(7) {
        for x in (0..usize::from(w)).step_by(7) {
            colours.insert(px(x, y));
        }
    }
    let at = match (args.get(4).and_then(|v| v.parse::<usize>().ok()), args.get(5).and_then(|v| v.parse::<usize>().ok())) {
        (Some(x), Some(y)) => {
            let c = px(x.min(usize::from(w) - 1), y.min(usize::from(h) - 1));
            format!(" at=#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
        }
        _ => String::new(),
    };
    println!("RDP-FRAME {w}x{h} updates={updates} colours={}{at}", colours.len());
    // TRANSOM_RDPSHOT_PNG=file: the picture too, to look at.
    if let Ok(path) = std::env::var("TRANSOM_RDPSHOT_PNG") {
        let f = std::fs::File::create(path)?;
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), u32::from(w), u32::from(h));
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(data)?;
    }
    Ok(())
}

mod danger {
    use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use tokio_rustls::rustls::{pki_types, DigitallySignedStruct, Error, SignatureScheme};

    /// The test server's certificate is its own (self-signed): accepted.
    #[derive(Debug)]
    pub(super) struct NoCertificateVerification;

    impl ServerCertVerifier for NoCertificateVerification {
        fn verify_server_cert(&self, _: &pki_types::CertificateDer<'_>, _: &[pki_types::CertificateDer<'_>], _: &pki_types::ServerName<'_>, _: &[u8], _: pki_types::UnixTime) -> Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, _: &[u8], _: &pki_types::CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(&self, _: &[u8], _: &pki_types::CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![SignatureScheme::RSA_PKCS1_SHA256, SignatureScheme::RSA_PKCS1_SHA384, SignatureScheme::RSA_PKCS1_SHA512, SignatureScheme::RSA_PSS_SHA256, SignatureScheme::RSA_PSS_SHA384, SignatureScheme::RSA_PSS_SHA512, SignatureScheme::ECDSA_NISTP256_SHA256, SignatureScheme::ECDSA_NISTP384_SHA384, SignatureScheme::ED25519]
        }
    }
}
