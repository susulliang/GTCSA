The lettering approximates the [seven gold characters](https://admin.cq.gov.cn/ywdt/jrcq/202409/t20240927_13664357.html)
using [Ma Shan Zheng](https://github.com/google/fonts/tree/main/ofl/mashanzheng)
by The Ma Shan Zheng Project Authors (2018, SIL OFL 1.1). The font is not bundled.
Run `python3 tools/make_cq_inscription.py /path/to/MaShanZheng-Regular.ttf` with Pillow 13.
The font SHA-256 is `6d2546bb189c732a8ca29af9e22457b152387d158aa459e4ac2ce1e51788b7fb`.

For a street-level check, run the game with
`--map chongqing_cbd --quality standard --screenshot inscription.png --screenshot-size 1600x900 --warmup 15 --tod 15.5 --cam-pos 361,85,705 --look-at 352.8,92.7,696.7`.
