[out:json][timeout:45];
// v0.2.12 signal and crossing sockets inside the bounded AOI.
// T owns the phases; this query only records where the snapshot has evidence.
// A tagged crossing is not proof of a signal, so the two are asked separately.
(
  node["highway"="traffic_signals"]({{bbox}});
  node["highway"="crossing"]({{bbox}});
  way["highway"="traffic_signals"]({{bbox}});
);
out body geom;
