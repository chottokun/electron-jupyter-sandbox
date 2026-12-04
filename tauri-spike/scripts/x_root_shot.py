#!/usr/bin/env python3
import sys
import gi
gi.require_version('Gdk', '3.0')
from gi.repository import Gdk
out = sys.argv[1]
disp = Gdk.Display.get_default()
win = disp.get_default_screen().get_root_window()
w, h = win.get_width(), win.get_height()
pb = Gdk.pixbuf_get_from_window(win, 0, 0, w, h)
pb.savev(out, 'png', [], [])
print('saved', out, w, h)
