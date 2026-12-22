# loadmeter

Shows the CPU usage of a PC on a physical output. A small Rust daemon (`loadmeterd`) reads the
current CPU usage and sends it over USB to an ESP32-C3 Super Mini, which outputs it as a PWM duty cycle
(for example to drive an analogue panel meter).

```
loadmeter/
├── firmware/    PlatformIO project (ESP32-C3, Arduino framework)
├── loadmeterd/  Rust daemon (Linux, macOS)
├── dac/         Circuit / PCB (Fritzing)
└── enclosure/   Enclosure (CAD and 3D-print files)
```

## How it works

```
CPU usage ──► loadmeterd ──USB CDC──► ESP32-C3 ──PWM──► output pin
(all cores)   duty 0-255   "load <n>"   firmware
```

- `loadmeterd` samples the CPU usage every 250 ms (like `htop`), averages it over all cores and
  scales 0–100 % to 0–255. A duty of 255 means every core is fully busy.
- The board is a plain USB CDC serial port. It is identified by VID `303A`, PID `1001` and its
  USB serial number (the chip's MAC address).

## Hardware

### Circuit (`dac/`)

`dac/dac.fzz` is a [Fritzing](https://fritzing.org/) project for the circuit between the PWM pin
(GPIO10) and the analogue meter. It includes a trimpot for adjusting the meter's full scale; run
`loadmeterd --calibrate` to hold the output at 255 while you set it.

### Enclosure (`enclosure/`)

The enclosure is made of a body, a lid and a bottom lid.

| File | Use |
|---|---|
| `loadmeter.FCStd` | FreeCAD source model. Edit this one. |
| `loadmeter-body.step`, `-lid.step`, `-bottom-lid.step` | STEP export of each part, for other CAD tools. |
| `loadmeter.3mf` | 3D-printing project. Open it in your slicer to print. |

## Firmware

Target: ESP32-C3 Super Mini (PlatformIO board `esp32-c3-devkitm-1`), Arduino framework, native USB
CDC (`ARDUINO_USB_MODE=1`, `ARDUINO_USB_CDC_ON_BOOT=1`).

```sh
pio run -d firmware                 # build (release); ~289 KB flash
pio run -d firmware -t upload       # flash
pio device monitor -d firmware      # serial monitor (115200)
```

### Protocol

ASCII lines ending in `\n` (`\r` is ignored), 115200 baud (the rate is nominal on native USB).

| Request | Reply | Notes |
|---|---|---|
| `id` | `loadmeter 1` | Firmware handshake. |
| `load <0-255>` | `ok <n>` | Sets the PWM duty. |
| anything else | `err cmd` | |
| `load` with a bad number | `err parse` / `err range` | Number must be a whole decimal with nothing after it. |
| line longer than 31 bytes | `err overflow` | The rest of the line is discarded. |

## loadmeterd

```sh
cd loadmeterd
cargo build --release            # binary: target/release/loadmeterd
```

### Usage

```
loadmeterd                       connect to the first board running loadmeter firmware
loadmeterd -s, --serial SN       connect only to the board with this USB serial number
loadmeterd -l, --list            list available loadmeter boards and exit
loadmeterd -c, --calibrate       send 255 (full scale) continuously, to adjust the meter's trimpot
```

- Candidates are USB devices with `303A:1001`. Each one is probed with `id`, and only boards that
  answer `loadmeter 1` are used, so other ESP32-C3s are skipped. Probing sends the text `id\n` to
  every such device and waits up to 0.5 s for a reply.
- `--list` shows only boards that could be opened. A board already held by another process is
  not listed.
- If no board is found at startup, or three commands in a row get no or a wrong reply, the daemon exits with an
  error. Run it under systemd or launchd (below) to have it restart and reconnect.
- CPU usage comes from the `sysinfo` crate (`/proc/stat` on Linux, the Mach API on macOS). Only
  Linux has been exercised so far; Windows is not supported.

### Running as a service

Example configuration is in `loadmeterd/dist/` (details in `loadmeterd/dist/README.md`):

- Linux: systemd unit, udev rule and sysusers entry. The unit runs as an unprivileged `loadmeter`
  user, and udev starts it when a matching board is plugged in.
- macOS: launchd plist (a user launch agent).

Install the binary first:

```sh
sudo cargo install --path loadmeterd --root /usr/local   # -> /usr/local/bin/loadmeterd
```

Linux:

```sh
cd loadmeterd/dist
sudo install -m644 sysusers.conf       /etc/sysusers.d/loadmeter.conf
sudo install -m644 99-loadmeter.rules  /etc/udev/rules.d/
sudo install -m644 loadmeterd.service  /etc/systemd/system/
sudo systemd-sysusers
sudo udevadm control --reload && sudo udevadm trigger
sudo systemctl enable --now loadmeterd
```

macOS:

```sh
cp loadmeterd/dist/de.marketing-factory.loadmeterd.plist ~/Library/LaunchAgents/
launchctl load ~/Library/LaunchAgents/de.marketing-factory.loadmeterd.plist
```

To pin a specific board, add `-s <SN>` to `ExecStart` in the service file, or to
`ProgramArguments` in the plist. Find the serial number with `loadmeterd --list`.
