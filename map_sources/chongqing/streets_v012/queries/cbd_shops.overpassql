[out:json][timeout:45];
// v0.2.12 storefront POIs, bounded to the covered districts.
// S may place a shop bay only where the position, level and provenance are
// reliable; a POI with no address or level tag stays a candidate, not a tenant.
(
  nwr["shop"]({{bbox}});
  nwr["amenity"~"^(restaurant|cafe|fast_food|pharmacy|bank)$"]({{bbox}});
);
out body geom;
