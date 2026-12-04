#!/usr/bin/env python3
"""Envia um atalho de teclado (ex.: ctrl+q) à janela em foco via XTest."""
import ctypes
import sys
import time

x11 = ctypes.cdll.LoadLibrary("libX11.so.6")
xtst = ctypes.cdll.LoadLibrary("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
x11.XStringToKeysym.restype = ctypes.c_ulong
x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XKeysymToKeycode.restype = ctypes.c_ubyte
x11.XFlush.argtypes = [ctypes.c_void_p]
xtst.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]

dpy = x11.XOpenDisplay(None)
names = {"ctrl": "Control_L", "shift": "Shift_L", "alt": "Alt_L"}
codes = [x11.XKeysymToKeycode(dpy, x11.XStringToKeysym(names.get(k, k).encode())) for k in sys.argv[1].split("+")]
for c in codes:
    xtst.XTestFakeKeyEvent(dpy, c, 1, 0)
    x11.XFlush(dpy)
    time.sleep(0.05)
for c in reversed(codes):
    xtst.XTestFakeKeyEvent(dpy, c, 0, 0)
    x11.XFlush(dpy)
    time.sleep(0.05)
