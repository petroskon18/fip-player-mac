# dmgbuild settings for the fiπ disk image.
# Used by bundle.sh:  dmgbuild -s tools/dmg_settings.py -D app=... -D background=... "fiπ" out.dmg
import os

app = defines["app"]  # noqa: F821  (injected by dmgbuild)
app_name = os.path.basename(app)

format = "UDZO"
compression_level = 9
filesystem = "HFS+"

files = [app]
symlinks = {"Applications": "/Applications"}

background = defines["background"]  # noqa: F821
# 660x400 content (matching the background) + 28 pt title bar.
window_rect = ((200, 120), (660, 428))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False

icon_size = 120
text_size = 13
# Icon centres — must match APP_X / APPS_X / ICON_Y in tools/make_dmg_bg.rs
icon_locations = {
    app_name: (170, 205),
    "Applications": (490, 205),
}
