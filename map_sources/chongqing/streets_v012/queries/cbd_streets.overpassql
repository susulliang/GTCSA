[out:json][timeout:45];
// v0.2.12 street network for the Chongqing CBD AOI.
// {{bbox}} is replaced by validated south,west,north,east numbers derived from
// assets/maps/chongqing_cbd/slice.json + walled_frame.json plus the 50 m halo.
// Only highway ways are requested: nodes referenced by these ways come back in
// `out body geom`, so geometry and node ids survive without a second query.
(
  way["highway"]({{bbox}});
);
out body geom;
