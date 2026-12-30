"""Private, metadata-only synthetic MPRIS fixture; no sound, files or host bus."""
import os
import pathlib
import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

root = pathlib.Path(os.environ["TMPROOT"])
assert os.environ["BD_DAILY_SMOKE"] == "private" and root.name.startswith("bd-daily-driver-smoke.")
DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName("org.mpris.MediaPlayer2.bd_player", bus)
player = "org.mpris.MediaPlayer2.Player"

class Fixture(dbus.service.Object):
    status = "Playing"
    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        assert interface == player
        return {"PlaybackStatus": dbus.String(self.status),
                **{name: dbus.Boolean(True) for name in ("CanControl", "CanPlay", "CanPause", "CanGoNext", "CanGoPrevious")},
                "Metadata": dbus.Dictionary({"mpris:trackid": dbus.ObjectPath("/synthetic/track"),
                                             "xesam:title": dbus.String("Evening Signal")}, signature="sv")}
    @dbus.service.method(player, in_signature="", out_signature="")
    def Pause(self):
        self.status = "Paused"
        (root / "mini-action").write_text("Pause")
    @dbus.service.method(player, in_signature="", out_signature="")
    def Play(self):
        self.status = "Playing"
        (root / "mini-action").write_text("Play")
    @dbus.service.method(player, in_signature="", out_signature="")
    def Previous(self):
        (root / "mini-action").write_text("Previous")
    @dbus.service.method(player, in_signature="", out_signature="")
    def Next(self):
        (root / "mini-action").write_text("Next")

obj = Fixture(name, "/org/mpris/MediaPlayer2")
(root / "mini-ready").touch()
GLib.MainLoop().run()
