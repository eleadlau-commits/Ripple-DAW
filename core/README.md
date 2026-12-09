# core

The song format shared by Ripple Workspace and Ripple Flowstate (the `DAW` repo). This is the one home
of that format: Flowstate pins a tagged version of this folder and its tests fail if its copy
differs.

Lands in M1: Flowstate's format 2 model (`app/features/material/model.js`) moves here as the
starting point, extended with `room.tracks`, `room.tempo` and clip edits (`trim`, `fade`, `gain`),
plus sample `.briktion` files both apps' tests must open. Fields are only ever added, never
renamed, so every saved and shared song keeps opening in both apps.
