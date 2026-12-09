# Troubleshooting

## Missing libraries when installing the `.deb`
If you used `dpkg -i` instead of `apt`, run `sudo apt --fix-broken install`. Ensure you are on Debian 13 (Trixie) `amd64` with GTK4 `>= 4.18` and GStreamer.

## Tracks show as "missing"
Verify that external drives or network shares are mounted before launching Sustain-AFC, and check that **Preferences → Advanced** points to the right folder. For symbolic links, check that the target exists, is readable, and contains a supported audio format.

## iPod does not appear
Confirm your USB cable carries data, verify Linux mounted the iPod with read/write permissions, and check the [Compatibility Matrix](compatibilidad.md). iOS devices (iPhone, iPad, iPod touch) are not supported.

## `.m4p` or Apple Music tracks do not play
DRM-protected files are not supported. Sustain-AFC does not include DRM circumvention.

## Last.fm session is not saved
Install `libsecret-tools` for `secret-tool` and a keyring service such as `gnome-keyring`. These are optional package suggestions.

## DAAP library sharing is not visible
Verify `avahi-daemon` is running (`systemctl status avahi-daemon`) and your local firewall permits mDNS (UDP 5353) and DAAP TCP port 3689.

## Transparent panels outside GNOME

Some panels (Preferences, for example) use named colours from the GNOME/libadwaita theme such as `@window_bg_color`. On Debian 13 with GNOME they render correctly. On other desktops or GTK4 themes that do not define those colours, the panel background may look transparent. **This has not been tested outside GNOME.** Workaround: add `@define-color window_bg_color #f6f5f4;` (or a dark colour for dark themes) to `~/.config/gtk-4.0/gtk.css` and restart Sustain-AFC.
