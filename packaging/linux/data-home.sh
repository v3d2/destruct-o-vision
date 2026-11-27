#!/usr/bin/env bash
# Sourced by the generated AppRun; do not change cwd (relative CLI paths matter).
export DOV_HOME="${DOV_HOME:-$HOME/Documents/Destruct-O-Vision}"
mkdir -p "$DOV_HOME" || exit 1
# Never share a registry containing paths to a host's different GStreamer.
export GST_REGISTRY_1_0="${XDG_CACHE_HOME:-$HOME/.cache}/destructovision/gstreamer-@VERSION@.bin"
mkdir -p "$(dirname "$GST_REGISTRY_1_0")" || exit 1
