# Rust3D SDR ACES display LUT

This 49³ LUT is baked from the [official OCIO ACES CG config](https://opencolorio.readthedocs.io/en/v2.4.2/configurations/aces_cg.html), with OpenColorIO 2.4.2.
It applies the **ACES 1.0 - SDR Video** view in the **ACES 1.3** CG config, from
scene-linear Rec.709/sRGB to the sRGB display. It is a sampled approximation of
that official OCIO output transform, not a fitted ACES-inspired filmic equation,
and not HDR display output. In particular this config/view will clip very bright SDR output as
appropriate to that view; the scene values should remain HDR until this stage.

## Runtime layout

- Little-endian `RGBA16Float`, 49×49×49 volume, tightly packed input.
  Red→x fastest, Green→y, Blue→z slowest; 8 bytes per voxel.
  For `queue.write_texture`, use `bytes_per_row=392`, `rows_per_image=49`.
- With exposure and bloom already evaluated in scene-linear sRGB, calculate
  each channel separately: `s = log2(1 + 100 * clamp(input, 0, 64)) / log2(6401)`.
  Normalized texel-centered sample coordinate: `(s * 48 + 0.5) / 49`.
  Use linear volume filtering (level zero, clamp to edge).
- The OCIO sRGB-encoded reference was decoded to **display-linear** before
  baking. Write the sampled RGB to an sRGB output attachment unchanged and
  let hardware do the one sRGB encode. Never add another gamma encode.
- Runtime negative input channels clamp to zero; values above 64 clamp to 64.
  Very saturated/gamut-boundary colors may show more interpolation error than
  normal scene colors. Do not use the LUT as an interchange color transform.

## Verification

`aces13_lut_qa.json` records the transform names, payload checksum, byte
expectations for GPU tests, and numerical errors after emulated trilinear volume
sampling and sRGB encoding. Over 30,000 deterministic exposure-varied RGB
samples, the 99th-percentile worst-channel-per-pixel error was 0.753 encoded
8-bit steps, mean channel error 0.095, and maximum 6.23. Intentionally
saturated-axis ramps had a 15.75-step worst outlier, while neutral error had a
maximum below 0.44 encoded 8-bit steps.

Reproduce with `python -m pip install opencolorio==2.4.2 numpy` followed by
`python bake_aces_lut.py`. No OCIO runtime dependency is required to use the
generated LUT. Retain the accompanying upstream license notices. ACES and
OpenColorIO are upstream names; no certification or affiliation is claimed.
