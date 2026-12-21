# Jiefangbei street materials

The four albedos below were generated for this scene with OpenAI image generation. They contain fictional shopfronts, campaigns, a glazed facade and a branch cutout. They are separate from the CC0 procedural manifest and the surveyed map data. No street photographs are embedded.

| Family | Layout | Model use |
| --- | --- | --- |
| cq_retail | 2 × 2, 1024 px | Tea, fashion, photography and bakery bays |
| cq_led_campaign | 2 × 2, 1024 px | Framed displays |
| cq_retail_glass | 8 panes × 4 floors, 1024 px | Two bays by 16.8 m per repeat |
| cq_leaf_spray | RGBA, 512 px | Double-sided outer branch cards |

All have 128 px companions. Run `python3 tools/make_cq_retail_channels.py` with Pillow to bake normals and packed ARM for the shop bays and curtain wall. The shop emission mask weights the brightest texels in each bay. Campaign panels retain flat normals and uniform ARM. Reflected buildings and interiors are baked into the albedos. The branch card uses the petal roughness map. Regenerate canopy and bedding materials with `python3 tools/make_cq_proc_textures.py --only cq_tree_foliage cq_tree_foliage_broad cq_petals` and Pillow 13.

[Street-level view](https://chine365.fr/images/1000x650/chongqing-11.jpg) and [plaza view](https://media-cdn.tripadvisor.com/media/attractions-splice-spp-720x480/08/6c/48/85.jpg) informed the tree spacing, paving contrast, illuminated shop bays and framed advertising. Placements are interpretive.

For comparisons use `--map chongqing_cbd --quality standard --screenshot-size 1600x900 --warmup 15 --tod 15.5` and one camera below with `--screenshot` and an output path.

- Square `--cam-pos 371,83.1,717 --look-at 348,89,689`
- Stone detail `--cam-pos 365,83.0,713 --look-at 345,82,694`
- Flower beds `--cam-pos 354,83.1,709 --look-at 318,86,670`
- Shops `--cam-pos 326,83.1,710 --look-at 266,89,704`
