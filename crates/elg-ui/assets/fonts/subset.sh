#!/bin/bash
# Makes the bundled fonts from the releases (see README.md). Needs fonttools (`pip install fonttools`).
#   subset.sh IN OUT LATIN|EXTENDED
# Both start from a variable font whose optical-size axis was pinned (Inter: `fonttools varLib.instancer
# InterVariable.ttf opsz=14`), and keep the weight axis, the features that text uses, and no hinting.
LATIN="U+0020-007E,U+00A0-017F,U+2010-2027,U+2030-203A,U+2044,U+20AC,U+2122,U+2190-2193,U+2212,U+2215,U+2260,U+2264,U+2265,U+FFFD"
EXTENDED="U+0180-024F,U+0370-03FF,U+0400-04FF,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2190-21FF,U+2200-22FF,U+2300-23FF,U+25A0-25FF,U+2600-26FF,U+2713,U+2717"
case "$3" in
  LATIN) RANGES="$LATIN" ;;
  EXTENDED) RANGES="$EXTENDED" ;;
  *) echo "usage: subset.sh IN OUT LATIN|EXTENDED"; exit 1 ;;
esac
pyftsubset "$1" --unicodes="$RANGES" --layout-features='kern,liga,calt,ccmp,locl,mark,mkmk,case,tnum,zero,ss01,cv11,frac,sups,subs' --no-hinting --desubroutinize --notdef-outline --name-IDs='*' --output-file="$2"
