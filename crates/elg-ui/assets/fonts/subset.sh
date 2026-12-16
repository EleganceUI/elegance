#!/bin/bash
# Subsets a variable font: Latin, Latin-1, Latin Extended-A/B, Greek, Cyrillic, punctuation, arrows, symbols.
# usage: subset.sh in.ttf out.ttf
U="U+0020-007E,U+00A0-024F,U+0370-03FF,U+0400-04FF,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2190-21FF,U+2200-22FF,U+2300-23FF,U+25A0-25FF,U+2600-26FF,U+2713,U+2717,U+FFFD"
pyftsubset "$1" --unicodes="$U" --layout-features='kern,liga,calt,ccmp,locl,mark,mkmk,case,tnum,zero,ss01,cv11,frac,sups,subs' --no-hinting --desubroutinize --notdef-outline --name-IDs='*' --output-file="$2"
