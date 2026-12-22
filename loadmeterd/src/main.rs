//! loadmeterd: periodically sends the current CPU usage (average over all
//! cores, scaled to 0-255) to the loadmeter board over USB CDC. The board is selected by its USB serial
//! number (the chip MAC) so other ESPs / serial devices are never touched.
//!
//! Usage: loadmeterd                 connect to the first board running our firmware
//!        loadmeterd -s, --serial SN connect to the board with this USB serial number
//!        loadmeterd -l, --list      list available loadmeter boards and exit
//!        loadmeterd -c, --calibrate send full scale (255) continuously, for meter calibration

use serialport::{ClearBuffer, SerialPort, SerialPortType};
use std::io::{BufRead, BufReader, Write};
use std::time::Duration;
use sysinfo::{CpuRefreshKind, RefreshKind, System};

const VID: u16 = 0x303A; // Espressif USB-Serial/JTAG
const PID: u16 = 0x1001;
const HELLO: &str = "loadmeter 1";
// Sample/send interval; doubles as heartbeat, so keep well below the firmware failsafe (2 s).
// Must stay >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL (200 ms) or readings are stale.
const POLL: Duration = Duration::from_millis(250);

// Consecutive failed `load` requests before giving up (service manager then restarts us).
const MAX_MISSES: u32 = 3;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Average usage over all cores in percent (0-100) -> duty 0-255.
fn duty_from_percent(pct: f32) -> u8 {
    (pct / 100.0).clamp(0.0, 1.0).mul_add(255.0, 0.5) as u8
}

/// All attached ESP32-C3 USB devices as (port name, serial number).
fn candidates() -> Result<Vec<(String, String)>> {
    Ok(serialport::available_ports()?
        .into_iter()
        .filter_map(|p| match p.port_type {
            SerialPortType::UsbPort(u) if u.vid == VID && u.pid == PID => {
                Some((p.port_name, u.serial_number.unwrap_or_default()))
            }
            _ => None,
        })
        .collect())
}

/// Sends one command line and returns the board's one-line reply.
fn request(port: &mut BufReader<Box<dyn SerialPort>>, cmd: &str) -> Result<String> {
    // Drop stale input (e.g. a late reply to a timed-out command), or replies stay off by one.
    port.consume(port.buffer().len());
    port.get_ref().clear(ClearBuffer::Input)?;
    port.get_mut().write_all(format!("{cmd}\n").as_bytes())?;
    let mut reply = String::new();
    port.read_line(&mut reply)?; // errors on read timeout
    Ok(reply.trim().to_string())
}

type Board = BufReader<Box<dyn SerialPort>>;

/// Opens the port and checks the firmware handshake, so a board is only
/// accepted if it really runs loadmeter firmware (not just any ESP32-C3).
fn open_board(name: &str) -> Result<Board> {
    let port = serialport::new(name, 115_200)
        .timeout(Duration::from_millis(500))
        .open()?;
    let mut port = BufReader::new(port);
    let id = request(&mut port, "id")?;
    if id != HELLO {
        return Err(format!("unexpected handshake reply: {id:?}").into());
    }
    Ok(port)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut serial, mut list, mut calibrate) = (None, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-l" | "--list" => list = true,
            "-c" | "--calibrate" => calibrate = true,
            "-s" | "--serial" => serial = Some(args.next().ok_or("--serial needs a value")?),
            _ => {
                return Err(format!(
                    "unknown argument {a:?}\nusage: loadmeterd [-l|--list] [-c|--calibrate] [-s|--serial SERIAL]"
                )
                .into());
            }
        }
    }

    let boards = candidates()?
        .into_iter()
        .filter(|(_, sn)| serial.as_ref().is_none_or(|s| sn.eq_ignore_ascii_case(s)));

    if list {
        // ponytail: sequential probe, ~0.5 s per non-loadmeter ESP (read timeout)
        for (name, sn) in boards {
            if open_board(&name).is_ok() {
                println!("{name}  serial={sn}");
            }
        }
        return Ok(());
    }

    let (name, sn, mut port) = boards
        .filter_map(|(name, sn)| open_board(&name).ok().map(|p| (name, sn, p)))
        .next()
        .ok_or("no loadmeter board found")?;
    eprintln!("connected to {name} (serial {sn})");
    if calibrate {
        eprintln!("calibration: sending 255 (full scale) until interrupted (Ctrl-C)");
    }

    // Usage is the delta between two refreshes, so prime once before the loop
    // (sysinfo works cross-platform: /proc/stat on Linux, host_processor_info on macOS).
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing().with_usage()),
    )?;
    std::thread::sleep(POLL);

    let mut misses = 0;
    loop {
        sys.refresh_cpu_usage();
        let duty = if calibrate {
            255
        } else {
            duty_from_percent(sys.global_cpu_usage())
        };

        let cmd = format!("load {duty}");
        let failure = match request(&mut port, &cmd) {
            Ok(reply) if reply == format!("ok {duty}") => None,
            Ok(reply) => Some(format!("board replied {reply:?}")),
            Err(e) => Some(e.to_string()),
        };
        if let Some(failure) = failure {
            misses += 1;
            eprintln!("{cmd:?} failed ({misses}/{MAX_MISSES}): {failure}");
            if misses >= MAX_MISSES {
                return Err("board stopped responding".into());
            }
        } else {
            misses = 0;
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::{duty_from_percent, request};
    use serialport::{SerialPort, TTYPort};
    use std::io::{BufRead, BufReader, Write};
    use std::time::Duration;

    #[test]
    fn request_discards_stale_replies() {
        let (mut board, mut host) = TTYPort::pair().unwrap();
        board.set_timeout(Duration::from_secs(1)).unwrap();
        host.set_timeout(Duration::from_secs(1)).unwrap();
        board.write_all(b"ok 1\n").unwrap(); // late reply to an earlier command
        std::thread::sleep(Duration::from_millis(50));
        let fake = std::thread::spawn(move || {
            let mut board = BufReader::new(board);
            board.read_line(&mut String::new()).unwrap();
            board.get_mut().write_all(b"ok 2\n").unwrap();
            board // keep open until the reply is read
        });
        let mut host = BufReader::new(Box::new(host) as Box<dyn SerialPort>);
        assert_eq!(request(&mut host, "load 2").unwrap(), "ok 2");
        fake.join().unwrap();
    }

    #[test]
    fn scales_and_clamps() {
        assert_eq!(duty_from_percent(0.0), 0);
        assert_eq!(duty_from_percent(50.0), 128);
        assert_eq!(duty_from_percent(100.0), 255);
        assert_eq!(duty_from_percent(250.0), 255);
    }
}
