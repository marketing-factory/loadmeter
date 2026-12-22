# Installing loadmeterd

Build and install the binary (any OS, needs Rust):

    sudo cargo install --path .. --root /usr/local     # -> /usr/local/bin/loadmeterd

## Linux (systemd + udev)

    sudo install -m644 sysusers.conf        /etc/sysusers.d/loadmeter.conf
    sudo install -m644 99-loadmeter.rules   /etc/udev/rules.d/
    sudo install -m644 loadmeterd.service   /etc/systemd/system/
    sudo systemd-sysusers
    sudo udevadm control --reload && sudo udevadm trigger
    sudo systemctl enable --now loadmeterd

The service also starts automatically whenever the board is plugged in.
Logs: `journalctl -u loadmeterd`.

## macOS (launchd)

    cp de.marketing-factory.loadmeterd.plist ~/Library/LaunchAgents/
    launchctl load ~/Library/LaunchAgents/de.marketing-factory.loadmeterd.plist

Logs: `/tmp/loadmeterd.log`. Uninstall with `launchctl unload ...`.
