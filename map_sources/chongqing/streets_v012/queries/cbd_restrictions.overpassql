[out:json][timeout:45];
// v0.2.12 turn restrictions around the AOI.
// Members outside the box are marked incomplete by the caller, never used to
// manufacture a permitted turn.  Style: declaration data, not a routing graph.
(
  relation["type"="restriction"]({{bbox}});
);
out body geom;
