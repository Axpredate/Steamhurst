#!/bin/sh
# Launcher for proot environments such as DroidDeck: no FUSE, and GPU OpenGL may not work.
HERE="$(dirname "$(readlink -f "$0")")"
if [ "$#" -eq 0 ]; then
  set -- gui
fi
if [ "$1" = gui ] || [ "$1" = ui ]; then
  "$HERE/steamhurst" "$@" && exit 0
  echo "Window failed to start. Retrying with software OpenGL." >&2
  export LIBGL_ALWAYS_SOFTWARE=1
fi
exec "$HERE/steamhurst" "$@"
