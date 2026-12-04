#!/usr/bin/env python3
"""Minimiza (iconifica) uma janela X11 pelo id, como o botão "–" faz."""
import ctypes
import sys

x11 = ctypes.cdll.LoadLibrary("libX11.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
x11.XIconifyWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int]
x11.XDefaultScreen.argtypes = [ctypes.c_void_p]
x11.XFlush.argtypes = [ctypes.c_void_p]
x11.XCloseDisplay.argtypes = [ctypes.c_void_p]

dpy = x11.XOpenDisplay(None)
if not dpy:
    sys.exit("sem display X11")
ok = x11.XIconifyWindow(dpy, int(sys.argv[1], 0), x11.XDefaultScreen(dpy))
x11.XFlush(dpy)
x11.XCloseDisplay(dpy)
sys.exit(0 if ok else 1)
