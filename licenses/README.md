# Éléments tiers

## MediaPipe (Google) : Apache 2.0

Texte complet : `Apache-2.0.txt`. Copyright The MediaPipe Authors.

- `app/assets/face_detector.onnx` et `app/assets/face_landmarks_detector.onnx` :
  modèles de `face_landmarker.task`, **modifiés** (convertis de TFLite en ONNX).
- `app/assets/canonical_face_model.obj` : non modifié.
- Poids des points stables dans `app/src/solver.rs`.

## opentrack : ISC

`app/assets/games.csv` (table issue de FaceTrackNoIR) et protocoles TrackIR, FreeTrack
et UDP, réécrits en Rust d'après opentrack, FreeTrack et linuxtrack.

Copyright (c) 2013-2015, 2017 Stanislaw Halik
Copyright (c) 2015 Wim Vriend

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

## Photo de test

`app/tests/astronaut.png` : Eileen Collins, NASA, domaine public.

TrackIR est une marque de NaturalPoint. Ce projet n'est pas affilié à NaturalPoint.