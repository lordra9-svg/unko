"""Scoring helpers shared by the SNES accuracy runner and its tests.

The comparator (`tools/snes-oracle/diff-frame.py`) reports both the raw pixel
agreement and a `uniform:` classification for the compared region. These
helpers turn that pair into ledger fields, so the "two blank frames with
different colours" case has one documented treatment instead of being scored
as a 0% rendering failure.
"""

import re

DIFFERING_NOTE = (
    "both frames are uniform over the compared region with different colours; "
    "a blank screen has no hardware-defined colour, so the frame is excluded"
)


def parse_uniform(text):
    """Return the comparator's `uniform:` classification, or None if absent."""
    match = re.search(
        r"^uniform:\s+(equal|differing|mixed|no)\s*$", text, re.MULTILINE
    )
    return match.group(1) if match else None


def video_fields(video_pct, uniform):
    """Map a comparator result to the ledger's video fields.

    * `equal`   - both sides blank with the same colour: already 100%, scored.
    * `differing` - both sides blank with different colours: no content to
      compare, so the frame is excluded and the row is flagged, not scored 0.
    * `mixed` / `no` - real output; keep the exact percentage.
    """
    if uniform == "differing":
        return {
            "video_pct": None,
            "uniform": "excluded",
            "uniform_note": DIFFERING_NOTE,
        }
    fields = {"video_pct": video_pct}
    if uniform is not None:
        fields["uniform"] = uniform
    return fields
