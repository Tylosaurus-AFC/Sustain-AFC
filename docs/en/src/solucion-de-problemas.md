# Troubleshooting

## The app does not open or libraries are missing when installing the `.deb`

- If you installed the package with `dpkg -i` instead of `apt`, dependencies may be missing. Run:
  ```bash
  sudo apt --fix-broken install
  ```
- Make sure you are using **Debian 13 (Trixie) `amd64`** or a distribution with compatible versions of GTK4 (`>= 4.18`) and GStreamer.

## My tracks appear as "missing" (exclamation mark)

- If your music is on an external drive or a network share, make sure it is mounted before opening Sustain-AFC.
- If you moved your music folder to another path, update **Library path** in **Preferences → Advanced** and scan again.
- If you use symbolic links, make sure the target exists, is readable, and uses a supported format.

## The iPod does not appear in the sidebar

- Check that the USB cable transfers data (some cables are charge-only).
- Check in your file manager whether Linux mounted the iPod volume and whether you have read and write permissions on that folder.
- Check the [Compatibility matrix](compatibilidad.md): iOS devices (iPhone, iPad, iPod touch) do not appear because they are not supported.

## Cannot play `.m4p` files or Apple Music tracks

`.m4p` files (FairPlay DRM) and Apple Music subscription tracks are encrypted with DRM. Sustain-AFC does not include, and will not include, tools to bypass DRM.

## Last.fm does not save the session

Check that your desktop keyring service is installed and running (`gnome-keyring` and `secret-tool`). On Debian 13, install `libsecret-tools` to get `secret-tool` (it is a suggested package, not a mandatory dependency).

## Library sharing (DAAP) does not appear on other computers

- Check that the `avahi-daemon` service is running (`systemctl status avahi-daemon`).
- Check that your local firewall allows mDNS traffic (UDP 5353) and TCP port 3689 on your local network.

## Transparent panels outside GNOME

Some panels (such as Preferences) use named colors from the GNOME/libadwaita theme, such as `@window_bg_color`. On Debian 13 with GNOME they look fine, but on other desktops or GTK4 themes that do not define those colors, the background may look transparent. **We have not tested this outside GNOME.** As a workaround, add `@define-color window_bg_color #f6f5f4;` (or a dark color if you use a dark theme) to `~/.config/gtk-4.0/gtk.css` and restart Sustain-AFC.
