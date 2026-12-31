#!/usr/bin/env python3
"""Contract-gate checks for one hk_downtown district submission (stdlib only).

Recomputes everything from the frozen plan_v0217 graph: footprint and chunk count,
parcel areas and corridor clearances, profile grades against schema limits, both
port samples with both-side crossing tests, and the greybox route stations.
Exit 0 = all checks pass, 1 = at least one failure.
"""
import json, math, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
DISTRICT = os.path.basename(HERE)
PLAN = os.path.abspath(os.path.join(HERE, '..', '..'))
S = json.load(open(os.path.join(PLAN, 'spines.json')))
P = json.load(open(os.path.join(PLAN, 'ports.json')))
SCHEMA = json.load(open(os.path.join(PLAN, 'schema.json')))
DJ = json.load(open(os.path.join(HERE, 'district.json')))
LIM = SCHEMA['limits']
EDGES = {e['id']: e for e in S['edges']}
PORTS = {p['id']: p for p in P['ports']}
PAIRS = {p['id']: p for p in P['pairs']}
BOUNDS = {}
for d in S['districts']:
    BOUNDS[d['id'].split(':')[-1]] = [[a[0], a[1], b[0], b[1]] for a, b in d['envelopes']]
FAILS = []
COUNT = [0]


def check(name, ok, detail=''):
    COUNT[0] += 1
    print(('PASS  ' if ok else 'FAIL  ') + name + ((' :: ' + detail) if detail else ''))
    if not ok:
        FAILS.append(name)


def area(poly):
    s = 0.0
    for (x0, z0), (x1, z1) in zip(poly, poly[1:] + poly[:1]):
        s += x0 * z1 - x1 * z0
    return abs(s) / 2.0


def inside(x, z, rects):
    return any(r[0] <= x < r[2] and r[1] <= z < r[3] for r in rects)


def seg_dist(p, a, b):
    px, pz = p; ax, az = a; bx, bz = b
    dx, dz = bx - ax, bz - az
    L = dx * dx + dz * dz
    t = 0.0 if L == 0 else max(0.0, min(1.0, ((px - ax) * dx + (pz - az) * dz) / L))
    return math.hypot(px - (ax + dx * t), pz - (az + dz * t)), t


def nearest(e, p):
    c = [(q[0], q[2]) for q in e['controls_x_y_z_m']]
    best = (1e9, 0.0)
    for i, (a, b) in enumerate(zip(c, c[1:])):
        d, t = seg_dist(p, a, b)
        if d < best[0]:
            best = (d, e['controls_x_y_z_m'][i][1] * (1 - t) + e['controls_x_y_z_m'][i + 1][1] * t)
    return best


def point_in(p, poly):
    x, z = p; ins = False
    for (x0, z0), (x1, z1) in zip(poly, poly[1:] + poly[:1]):
        if (z0 > z) != (z1 > z):
            xi = x0 + (z - z0) * (x1 - x0) / (z1 - z0)
            if xi > x:
                ins = not ins
    return ins


def strict_in(p, poly, e=0.06):
    x, z = p
    return all(point_in((x + dx, z + dz), poly) for dx, dz in ((0, 0), (e, 0), (-e, 0), (0, e), (0, -e)))


def pos_overlap(a, b, step=1.0):
    xs = [p[0] for p in a]; zs = [p[1] for p in a]
    x = min(xs) + step
    while x < max(xs):
        z = min(zs) + step
        while z < max(zs):
            if strict_in((x, z), a) and strict_in((x, z), b):
                return True
            z += step
        x += step
    return False


def sample(e, s):
    st = e['stations_m']; c = e['controls_x_y_z_m']
    s = max(0.0, min(st[-1], s))
    i = 0
    while i < len(st) - 2 and s > st[i + 1]:
        i += 1
    L = st[i + 1] - st[i]
    t = 0.0 if L == 0 else (s - st[i]) / L
    pos = [c[i][k] + (c[i + 1][k] - c[i][k]) * t for k in range(3)]
    d = [c[i + 1][k] - c[i][k] for k in range(3)]
    n = math.sqrt(sum(v * v for v in d))
    return dict(pos=pos, tangent=[v / n for v in d], grade=e['grades_pct'][i], level=e['level'],
                surface=e['surface'])


def cross_plane(e, axis, value, s0, s1, step=0.05):
    n = max(2, int(abs(s1 - s0) / step))
    ai = 0 if axis == 'x' else 2
    prev = sample(e, s0); pd = prev['pos'][ai] - value; sprev = s0
    for k in range(1, n + 1):
        s = s0 + (s1 - s0) * k / n
        cur = sample(e, s)
        cd = cur['pos'][ai] - value
        if pd == 0 or pd * cd < 0:
            t = 0.0 if pd == cd else pd / (pd - cd)
            pos = [prev['pos'][j] + (cur['pos'][j] - prev['pos'][j]) * t for j in range(3)]
            pos[ai] = value
            return dict(pos=pos, before=prev, after=cur, station=sprev + (s - sprev) * t)
        prev, pd, sprev = cur, cd, s
    return None


def one_side(port, pair, direction, run=12.0):
    e = EDGES[port['edge_id']]
    axis = pair['border']['axis']; value = pair['border']['value']
    sp = port['station_m']; L = e['stations_m'][-1]
    s0, s1 = (sp - run, sp + run) if direction == 'owner_to_neighbour' else (sp + run, sp - run)
    s0 = max(0.0, min(L, s0)); s1 = max(0.0, min(L, s1))
    cr = cross_plane(e, axis, value, s0, s1)
    start = sample(e, s0); end = sample(e, s1)
    if cr is None:
        return dict(ok=False, why='no border crossing found')
    dpos = math.sqrt(sum((cr['pos'][k] - port['pos'][k]) ** 2 for k in range(3)))
    along = abs(cr['pos'][0] - port['pos'][0]) if axis == 'z' else abs(cr['pos'][2] - port['pos'][2])
    exp_side = port['owner_district'] if direction == 'owner_to_neighbour' else port['affected_districts'][0]
    got_side = port['affected_districts'][0] if direction == 'owner_to_neighbour' else port['owner_district']
    rise = end['pos'][1] - start['pos'][1]
    # integrate the declared grades over the marched stations
    exp_rise = 0.0; n = 480
    lo, hi = min(s0, s1), max(s0, s1)
    for k in range(n):
        a = lo + (hi - lo) * k / n; b = a + (hi - lo) / n
        exp_rise += sample(e, (a + b) / 2)['grade'] / 100.0 * (b - a)
    if s1 < s0:
        exp_rise = -exp_rise
    ok = (dpos <= LIM['port_position_tolerance_m'] and along <= LIM['port_border_tolerance_m']
          and cr['before']['surface'] == cr['after']['surface']
          and cr['before']['surface'] == port['surface_id']
          and cr['before']['level'] == cr['after']['level'] == port['level']
          and abs(cr['before']['grade']) <= LIM['max_grade_pct'][port['mode']]
          and port['clear_width_m'] >= LIM['min_clear_width_m'][port['mode']]
          and abs(abs(rise) - abs(exp_rise)) <= 0.10
          and inside(start['pos'][0], start['pos'][2], BOUNDS[exp_side])
          and inside(end['pos'][0], end['pos'][2], BOUNDS[got_side]))
    return dict(ok=ok, pos_delta=dpos, along=along, rise=rise, exp_rise=exp_rise,
                from_side=exp_side, to_side=got_side)


# ---------------------------------------------------------------- checks
name = DJ['district']
dist = [d for d in S['districts'] if d['id'] == 'hk026:district:' + name]
check('district exists in spines.json', len(dist) == 1, name)
if dist:
    d0 = dist[0]
    check('district label matches', d0['label'] == DJ['label'], DJ['label'])
    check('district owner matches', d0['owner'] == DJ['owner'], DJ['owner'])
    check('district chunk count matches spines', d0['chunks'] == DJ['footprint']['chunk_count'],
          '%s vs %s' % (d0['chunks'], DJ['footprint']['chunk_count']))
    env = [[a[0], a[1], b[0], b[1]] for a, b in d0['envelopes']]
    check('declared footprint equals frozen envelopes', env == DJ['footprint']['bounds'],
          '%s vs %s' % (DJ['footprint']['bounds'], env))

chunks = [c for c in S['chunks'] if c['district'] == name]
check('chunk count 8/8/8/20/16 rule', len(chunks) == DJ['footprint']['chunk_count'],
      '%d chunks' % len(chunks))
bad = []
for c in chunks:
    x, z = c['coord'][0] * 128, c['coord'][1] * 128
    if not (inside(x + 1, z + 1, DJ['footprint']['bounds']) and
            inside(x + 127, z + 127, DJ['footprint']['bounds'])):
        bad.append(c['id'])
check('every chunk lies inside the declared footprint', not bad, ', '.join(bad))
check('chunk dispositions recorded', len(DJ['footprint']['chunks']) == len(chunks),
      '%d rows' % len(DJ['footprint']['chunks']))

parcels = [p for p in DJ['parcels']]
for p in parcels:
    poly = [tuple(q) for q in p['polygon_xz']]
    a = area(poly)
    check('parcel area ' + p['id'].split(':')[-1], abs(a - p['area_m2']) <= 1.0, '%.1f vs %.1f' % (a, p['area_m2']))
    out = [q for q in poly if not inside(q[0], q[1], DJ['footprint']['bounds'])]
    check('parcel inside footprint ' + p['id'].split(':')[-1], not out, str(out))
    tight = []
    for e in S['edges']:
        if e['level'] in ('arcade', 'upper'):
            continue
        d, y = min(nearest(e, q) for q in poly)
        need = e['width_m'] / 2 + (3.0 if e['mode'] in ('road', 'tram') else 1.0)
        if d < need:
            tight.append('%s %.1f<%.1f' % (e['id'].split(':')[-1], d, need))
    check('parcel clear of ground corridors ' + p['id'].split(':')[-1], not tight, ', '.join(tight))
for i in range(len(parcels)):
    for j in range(i + 1, len(parcels)):
        a = [tuple(q) for q in parcels[i]['polygon_xz']]
        b = [tuple(q) for q in parcels[j]['polygon_xz']]
        check('no parcel overlap %s/%s' % (parcels[i]['id'].split(':')[-1], parcels[j]['id'].split(':')[-1]),
              not pos_overlap(a, b))

for o in DJ['open_space']:
    poly = [tuple(q) for q in o['polygon_xz']]
    a = area(poly)
    check('open space area ' + o['id'].split(':')[-1], abs(a - o['area_m2']) <= 1.0, '%.1f vs %.1f' % (a, o['area_m2']))
    out = [q for q in poly if not inside(q[0], q[1], DJ['footprint']['bounds'])]
    check('open space inside footprint ' + o['id'].split(':')[-1], not out, str(out))
    tight = []
    for e in S['edges']:
        if e['level'] in ('arcade', 'upper'):
            continue
        d, y = min(nearest(e, q) for q in poly)
        need = e['width_m'] / 2 + (3.0 if e['mode'] in ('road', 'tram') else 1.0)
        if d < need:
            tight.append('%s %.1f<%.1f' % (e['id'].split(':')[-1], d, need))
    check('open space clear of ground corridors ' + o['id'].split(':')[-1], not tight, ', '.join(tight))
    for p in parcels:
        check('open space does not overlap %s' % p['id'].split(':')[-1],
              not pos_overlap(poly, [tuple(q) for q in p['polygon_xz']]))

ids = set(c['id'] for c in S['chunks'])
eids = set(e['id'] for e in S['edges'])
bad = []
for ex in DJ['exclusions']:
    if ex['kind'] == 'chunk' and ex['ref'] not in ids:
        bad.append(ex['ref'])
    if ex['kind'] in ('swept_corridor', 'structure_owner', 'structure') and ex['ref'] not in eids:
        if not any(s['id'] == ex['ref'] for s in S['structures']):
            bad.append(ex['ref'])
prop = set(DJ['profile'].get('surface_ids', []))
if prop:
    bad = [b for b in bad if b not in prop]
check('every exclusion references a frozen graph id or a declared proposed surface', not bad, ', '.join(bad))

for lc in DJ['profile']['level_changes']:
    tag = lc['from_level'] + '->' + lc['to_level']
    check('profile grade within limit ' + tag,
          abs(lc['grade_pct']) <= LIM['max_grade_pct'][lc['mode']],
          '%.2f <= %g' % (lc['grade_pct'], LIM['max_grade_pct'][lc['mode']]))
    check('profile width within limit ' + tag,
          lc['clear_width_m'] >= LIM['min_clear_width_m'][lc['mode']],
          '%.2f >= %g' % (lc['clear_width_m'], LIM['min_clear_width_m'][lc['mode']]))
    check('profile grade matches run and rise ' + tag,
          abs(abs(lc['grade_pct']) - 100.0 * abs(lc['to_y_m'] - lc['from_y_m']) / lc['run_m']) <= 0.5,
          '%.2f vs %.2f' % (lc['grade_pct'], 100.0 * abs(lc['to_y_m'] - lc['from_y_m']) / lc['run_m']))
    for eid in lc['edge_ids']:
        e = EDGES.get(eid)
        check('profile edge exists ' + eid.split(':')[-1], e is not None)
        if not e:
            continue
        check('profile edge grade ' + eid.split(':')[-1],
              e['max_abs_grade_pct'] <= LIM['max_grade_pct'][e['mode']],
              '%.2f <= %g' % (e['max_abs_grade_pct'], LIM['max_grade_pct'][e['mode']]))
        check('profile edge width ' + eid.split(':')[-1],
              e['width_m'] >= LIM['min_clear_width_m'][e['mode']],
              '%.2f >= %g' % (e['width_m'], LIM['min_clear_width_m'][e['mode']]))
        ys = (e['controls_x_y_z_m'][0][1], e['controls_x_y_z_m'][-1][1])
        check('profile edge heights ' + eid.split(':')[-1],
              abs(min(ys) - min(lc['from_y_m'], lc['to_y_m'])) <= 0.05 and
              abs(max(ys) - max(lc['from_y_m'], lc['to_y_m'])) <= 0.05, str(ys))

for pr in DJ['ports']:
    pid = pr['id']
    live = PORTS.get(pid)
    check('port exists in ports.json ' + pid.split(':')[-1], live is not None)
    if not live:
        continue
    touches = (live['owner_district'] == name) or (name in live['affected_districts'])
    check('port touches this district ' + pid.split(':')[-1], touches,
          'owner %s, affected %s' % (live['owner_district'], live['affected_districts']))
    e = EDGES[live['edge_id']]
    s = sample(e, live['station_m'])
    dp = math.sqrt(sum((s['pos'][k] - live['pos'][k]) ** 2 for k in range(3)))
    check('port position resamples ' + pid.split(':')[-1], dp <= LIM['port_position_tolerance_m'], '%.6f m' % dp)
    check('port grade resamples ' + pid.split(':')[-1], abs(s['grade'] - live['grade_pct']) <= LIM['grade_tolerance_pct'],
          '%.6f' % abs(s['grade'] - live['grade_pct']))
    check('port surface resamples ' + pid.split(':')[-1], s['surface'] == live['surface_id'])
    pair = PAIRS[live['pair_id']]
    a = one_side(live, pair, 'owner_to_neighbour')
    b = one_side(live, pair, 'neighbour_to_owner')
    check('port crossing test owner->neighbour ' + pid.split(':')[-1], a['ok'],
          'pos %.4f m, along %.4f m, rise %.3f m' % (a['pos_delta'], a['along'], a['rise']))
    check('port crossing test neighbour->owner ' + pid.split(':')[-1], b['ok'],
          'pos %.4f m, along %.4f m, rise %.3f m' % (b['pos_delta'], b['along'], b['rise']))

rt = DJ['route']
pts = rt['points_xz']; st = rt['stations_m']; lv = rt['levels_m']
check('route counts agree', len(pts) == len(st) == len(lv), '%d/%d/%d' % (len(pts), len(st), len(lv)))
check('route starts at station 0', abs(st[0]) < 1e-9)
check('route stations increase', all(b > a for a, b in zip(st, st[1:])))
rec = [0.0]
for a, b in zip(pts, pts[1:]):
    rec.append(rec[-1] + math.hypot(b[0] - a[0], b[1] - a[1]))
check('route stations equal measured distances',
      max(abs(x - y) for x, y in zip(st, rec)) <= 0.15,
      'max delta %.3f m' % max(abs(x - y) for x, y in zip(st, rec)))
exempt = set(rt.get('bounds_exempt_indices', []))
out = [i for i, p in enumerate(pts) if i not in exempt and not inside(p[0], p[1], DJ['footprint']['bounds'])]
check('route inside footprint (declared exceptions only)', not out, str(out))
check('route station poses present', len(rt['station_poses']) == len(pts))

# ---------------------------------------------------------------- measured baseline
PRE = os.path.abspath(os.path.join(PLAN, '..'))
FR = json.load(open(os.path.join(PRE, 'v024_world_fixture.json')))['frontage']
BL = json.load(open(os.path.join(PRE, 'building_lots.json')))
MM = json.load(open(os.path.join(PRE, 'metamap.json')))

frows = [r for r in FR if r['district'] == name]
cov = sum(r['covered_frontage_m'] for r in frows)
bui = sum(r['buildable_frontage_m'] for r in frows)
meas_blank = max(r['longest_blank_m'] for r in frows)
meas_pct = 100.0 * cov / bui
m = DJ['metrics']['longest_blank_eligible_frontage_m']
check('frontage baseline longest blank recomputes', abs(m['before_measured'] - meas_blank) <= 0.01,
      '%.2f vs %.2f' % (m['before_measured'], meas_blank))
m = DJ['metrics']['pct_frontage_served_by_doors_or_active_uses']
check('frontage baseline served percent recomputes', abs(m['before_measured'] - meas_pct) <= 0.01,
      '%.2f vs %.2f' % (m['before_measured'], meas_pct))

lots = [l for c in BL['chunks'] if c['district'] == name for l in c['lots']]
sil_before = set(l['archetype'] for l in lots)
sil_kept = set(l['archetype'] for l in lots
               if not any(point_in(tuple(l['center']), [tuple(q) for q in p['polygon_xz']]) for p in parcels))
sil_after = sil_kept | set(p['silhouette'] for p in parcels)
m = DJ['metrics']['distinct_silhouettes']
check('silhouette baseline recomputes', len(sil_before) == m['before_measured'],
      '%d vs %d' % (len(sil_before), m['before_measured']))
check('silhouette target recomputes', len(sil_after) == m['after_proposed'],
      '%d vs %d' % (len(sil_after), m['after_proposed']))

deg = {}
for l in MM['lanes']:
    for k in (l['from_node'], l['to_node']):
        deg[k] = deg.get(k, 0) + 1
cb = MM['city_bounds']


def stub(n):
    x, z = n['pos'][0], n['pos'][2]
    return (abs(x - cb['min'][0]) < 4 or abs(x - cb['max'][0]) < 4
            or abs(z - cb['min'][2]) < 4 or abs(z - cb['max'][2]) < 4)


nodes = [n for n in MM['nodes'] if inside(n['pos'][0], n['pos'][2], DJ['footprint']['bounds'])]
ends = [n for n in nodes if deg.get(n['id'], 0) == 1 and not stub(n)]
m = DJ['metrics']['public_dead_ends']
check('dead-end baseline recomputes', len(ends) == m['before_measured'],
      '%d vs %d (%s)' % (len(ends), m['before_measured'],
                         ', '.join(n['name'] for n in ends) or 'none'))
lv = set(round(n['pos'][1], 2) for n in nodes if n['pos'][1] >= 0.5 and 'flyover' not in n['name'])
m = DJ['metrics']['playable_level_changes']
check('level-change baseline recomputes', len(lv) == m['before_measured'],
      '%d vs %d %s' % (len(lv), m['before_measured'], sorted(lv)))

DIRECTION = {'longest_blank_eligible_frontage_m': 'down', 'pct_frontage_served_by_doors_or_active_uses': 'up',
             'playable_level_changes': 'up', 'distinct_silhouettes': 'up', 'public_dead_ends': 'down'}
for key, way in DIRECTION.items():
    mm = DJ['metrics'].get(key)
    ok = mm is not None and 'before_measured' in mm and 'after_proposed' in mm
    check('baseline metric present ' + key, ok)
    if ok:
        good = (mm['after_proposed'] <= mm['before_measured']) if way == 'down' \
            else (mm['after_proposed'] >= mm['before_measured'])
        check('baseline metric moves the right way ' + key, good,
              '%s -> %s' % (mm['before_measured'], mm['after_proposed']))

# ---------------------------------------------------------------- F2: signed port copy == ports.json
PORT_SIG_FIELDS = ('status', 'signed_by', 'signed_at')
PORT_GEO_FIELDS = ('pos', 'tangent', 'yaw_deg', 'grade_pct', 'clear_width_m')
for pr in DJ['ports']:
    pid = pr['id'].split(':')[-1]
    live = PORTS[pr['id']]
    check('F2 port status copy %s' % pid, pr.get('status') == live.get('status'),
          '%s vs %s' % (pr.get('status'), live.get('status')))
    check('F2 port signed_by copy %s' % pid, pr.get('signed_by') == live.get('signed_by'),
          '%s vs %s' % (pr.get('signed_by'), live.get('signed_by')))
    check('F2 port signed_at copy %s' % pid, pr.get('signed_at') == live.get('signed_at'),
          '%s vs %s' % (pr.get('signed_at'), live.get('signed_at')))
    geo = {f: pr.get(f) for f in PORT_GEO_FIELDS}
    live_geo = {f: live.get(f) for f in PORT_GEO_FIELDS}
    check('F2 port geometry copy %s' % pid, geo == live_geo,
          'pos/tangent/yaw/grade/width differ from ports.json')
    check('F2 port width copy %s' % pid, pr.get('width_m') == live.get('clear_width_m'),
          '%s vs %s' % (pr.get('width_m'), live.get('clear_width_m')))

# ---------------------------------------------------------------- 20-chunk detail
COST_MODEL = {
    'crescent_podium': dict(high=852, hlod=24, signs=5,
        mats=['HkMosaicTileCream', 'TerrazzoPodiumStone', 'BrutalistBoardConcrete',
              'CurtainGlassWarm', 'CorrugatedRollShutter', 'SidewalkPavingBlocks']),
    'stepped_terrace': dict(high=936, hlod=48, signs=5,
        mats=['HkMosaicTileCream', 'HkMosaicTileTeal', 'TerrazzoPodiumStone', 'BrutalistBoardConcrete',
              'GraniteRetainingWall', 'CurtainGlassWarm', 'CorrugatedRollShutter', 'SidewalkPavingBlocks']),
    'perforated_megablock': dict(high=996, hlod=36, signs=2,
        mats=['BrutalistBoardConcrete', 'HkMosaicTileTeal', 'CurtainGlassModern',
              'GraniteRetainingWall', 'CorrugatedRollShutter', 'SidewalkPavingBlocks']),
    'recessed_service_base': dict(high=552, hlod=24, signs=2,
        mats=['GraniteRetainingWall', 'BrutalistBoardConcrete', 'CorrugatedRollShutter',
              'CurtainGlassModern', 'SidewalkPavingBlocks']),
}
DETAIL = DJ.get('chunk_detail', [])
chunk_ids = set(c['id'] for c in S['chunks'] if c['district'] == name)
check('all 20 chunks detailed', len(DETAIL) == 20 and set(r['chunk'] for r in DETAIL) == chunk_ids,
      '%d rows' % len(DETAIL))
bad = sorted(set(r for row in DETAIL for r in row['recipe_counts']) - set(COST_MODEL))
check('every recipe id is a W3 kit id', not bad, ', '.join(bad))
bad = [r['chunk'] for r in DETAIL if r['disposition'] == 'excluded' and r['masses'] != 0]
check('excluded chunks carry no massing', not bad, ', '.join(bad))
bad = [r['chunk'] for r in DETAIL if r['disposition'] == 'reworked' and r['masses'] < 1]
check('every reworked chunk carries massing', not bad, ', '.join(bad))
bad = []
for row in DETAIL:
    authored = sum(p['doors'] for p in DJ['parcels'] if p['id'] in row['authored_parcels'])
    expect = authored + (row['masses'] - len(row['authored_parcels']))
    if row['doors'] != expect:
        bad.append('%s %d!=%d' % (row['chunk'], row['doors'], expect))
check('chunk door counts recompute', not bad, ', '.join(bad))
for row in DETAIL:
    high = hlod = signs = 0
    mats = set()
    for rid, n in row['recipe_counts'].items():
        c = COST_MODEL[rid]
        high += c['high'] * n
        hlod += c['hlod'] * n
        signs += c['signs'] * n
        mats.update(c['mats'])
    got = dict(high_tris=high, hlod_tris=hlod, high_batches=min(12, len(mats)), signs=signs)
    check('chunk cost recomputes %s' % row['chunk'].split(':')[-1], row['cost'] == got,
          '%s vs %s' % (row['cost'], got))
authored_ids = set(p['id'] for p in DJ['parcels'])
bad = []
for p in DJ['parcels']:
    if p.get('recipe') not in COST_MODEL:
        bad.append(p['id'])
        continue
    cx = sum(q[0] for q in p['polygon_xz']) / len(p['polygon_xz'])
    cz = sum(q[1] for q in p['polygon_xz']) / len(p['polygon_xz'])
    owner = [r for r in DETAIL if p['id'] in r['authored_parcels']]
    if len(owner) != 1:
        bad.append('%s owners=%d' % (p['id'], len(owner)))
        continue
    row = owner[0]
    x0, z0, x1, z1 = row['rect_xz']
    if not (x0 <= cx < x1 and z0 <= cz < z1):
        bad.append('%s centroid outside %s' % (p['id'], row['chunk']))
check('authored parcels resolve to one detailed chunk', not bad, ', '.join(bad))
covered = set(p for r in DETAIL for p in r['authored_parcels'])
check('every authored parcel is claimed exactly once', covered == authored_ids,
      '%d covered' % len(covered))

# ---------------------------------------------------------------- per-chunk envelope
env = DJ['detail_cost']['per_chunk_envelope']
hot = max(DETAIL, key=lambda r: (r['cost']['high_tris'], r['cost']['hlod_tris'], r['cost']['high_batches']))
check('per-chunk high-tris envelope matches detail', env['max_high_tris'] == hot['cost']['high_tris'],
      '%s %d' % (hot['chunk'], hot['cost']['high_tris']))
check('per-chunk HLOD stays inside 1500 per parcel',
      all(r['cost']['hlod_tris'] <= 1500 * max(1, r['masses']) for r in DETAIL))
check('per-chunk batches stay inside 12 atlas tiles',
      all(r['cost']['high_batches'] <= 12 for r in DETAIL))

# ---------------------------------------------------------------- valley and link
valley = [o for o in DJ['open_space'] if o['id'].endswith('long_valley')]
check('long valley open space present', len(valley) == 1)
if valley:
    vpoly = [tuple(q) for q in valley[0]['polygon_xz']]
    check('long valley area unchanged', abs(area(vpoly) - 10608.0) <= 1.0, '%.1f' % area(vpoly))
    overlap = [p['id'] for p in DJ['parcels'] if pos_overlap(vpoly, [tuple(q) for q in p['polygon_xz']], 2.0)]
    check('no parcel fills the long valley', not overlap, ', '.join(overlap))
links = DJ.get('links', [])
check('exactly one above-grade link', len(links) == 1, '%d' % len(links))
if links:
    l = links[0]
    run = math.hypot(l['to_pos'][0] - l['from_pos'][0], l['to_pos'][2] - l['from_pos'][2])
    check('link run matches its two doors', abs(run - l['run_m']) <= 0.1, '%.3f vs %.3f' % (run, l['run_m']))
    check('link width meets the stair minimum', l['clear_width_m'] >= LIM['min_clear_width_m'][l['mode']])
    check('link does not enter the valley', l['crosses_valley'] is False and not
          point_in(((l['from_pos'][0] + l['to_pos'][0]) / 2.0, (l['from_pos'][2] + l['to_pos'][2]) / 2.0),
                   [tuple(q) for q in valley[0]['polygon_xz']]))
    origin = [r['chunk'] for r in DETAIL if l['id'] in r['above_grade_links'] and r.get('link_role') == 'origin']
    landing = [r['chunk'] for r in DETAIL if l['id'] in r['above_grade_links'] and r.get('link_role') == 'landing']
    check('link has one origin and one landing chunk', len(origin) == 1 and len(landing) == 1,
          '%s / %s' % (origin, landing))

# ---------------------------------------------------------------- staged seams stay pending
staged = set(p['id'] for p in P.get('pending_ports', []))
blob = json.dumps(DJ)
used = [s for s in staged if s in blob]
check('no staged seam id is consumed', not used, ', '.join(used))
check('staged seams remain pending and unbound',
      all(p['status'] == 'pending' and p['bound'] is False for p in P.get('pending_ports', [])))

# ---------------------------------------------------------------- pose manifest, route replay, cost table
REPO = os.path.abspath(os.path.join(HERE, '..', '..', '..', '..', '..', '..'))
CAP = os.path.join(REPO, 'captures', 'v026', 'wan_chai')
pm_path = os.path.join(CAP, 'pose_manifest.json')
check('pose manifest present', os.path.exists(pm_path))
if os.path.exists(pm_path):
    PM = json.load(open(pm_path))
    ids = set(p['id'] for p in PM['poses'])
    need = {'P1_oblique_guideway', 'P2_reverse_service', 'P3_camera_height_walkthrough',
            'P4_signs_on', 'P5_signs_off', 'P6_in_traffic_observe', 'P7_above_grade_link',
            'P8_cross_underneath'}
    check('precision and playable pose ids present', need <= ids, ', '.join(sorted(need - ids)))
    bad = []
    for p in PM['poses']:
        x, z = p['pos'][0], p['pos'][2]
        if not inside(x, z, DJ['footprint']['bounds']):
            bad.append(p['id'])
        if '--cam-pos' not in p.get('cli', ''):
            bad.append(p['id'] + ' cli')
    check('every pose sits in the footprint and has a CLI', not bad, ', '.join(bad))
    on = [p for p in PM['poses'] if p['id'] == 'P4_signs_on'][0]
    off = [p for p in PM['poses'] if p['id'] == 'P5_signs_off'][0]
    check('signs on/off share one pose', on['pos'] == off['pos'] and on['yaw_rad'] == off['yaw_rad']
          and on['pitch_rad'] == off['pitch_rad'] and on.get('signs') == 'on' and off.get('signs') == 'off')
    check('in-traffic observation is environment-skipped',
          [p for p in PM['poses'] if p['id'] == 'P6_in_traffic_observe'][0]['status'] == 'environment_skipped')

rp_path = os.path.join(CAP, 'route_replay.json')
check('route replay present', os.path.exists(rp_path))
if os.path.exists(rp_path):
    RR = json.load(open(rp_path))
    check('route replay station count matches the route', RR['checks']['station_count'] == len(rt['points_xz']))
    check('route replay recomputes distances', RR['checks']['distance_recomputed_max_delta_m'] <= 0.15,
          '%.4f m' % RR['checks']['distance_recomputed_max_delta_m'])
    check('route replay crosses the +7 m level change', RR['checks']['level_change_count'] >= 1)

ct_path = os.path.join(CAP, 'cost_table.json')
check('cost table present', os.path.exists(ct_path))
if os.path.exists(ct_path):
    CT = json.load(open(ct_path))
    check('cost table has 20 rows', len(CT['per_chunk']) == 20)
    cmap = {r['chunk']: r for r in CT['per_chunk']}
    check('cost table matches district detail',
          all(cmap[r['chunk']]['high_tris'] == r['cost']['high_tris'] and
              cmap[r['chunk']]['hlod_tris'] == r['cost']['hlod_tris'] and
              cmap[r['chunk']]['high_batches'] == r['cost']['high_batches'] for r in DETAIL))

fs_path = os.path.join(CAP, 'FIRST_SLICE.md')
check('first-slice handoff present', os.path.exists(fs_path))
if os.path.exists(fs_path):
    fs = open(fs_path).read()
    check('first slice names the prerequisite and the skip',
          '5d4e42f' in fs and 'environment-skipped' in fs)

diff_path = os.path.join(CAP, 'port_signature.diff')
check('port signature diff present', os.path.exists(diff_path))
if os.path.exists(diff_path):
    check('port signature diff records status/signed_by', 'status =' in open(diff_path).read())

# ---------------------------------------------------------------- v0.2.7 D4 compliance
import hashlib

SU = json.load(open(os.path.join(PLAN, 'surfaces', 'surfaces.json')))
FSL = json.load(open(os.path.join(REPO, 'captures', 'v027', 'w1-overlay', 'inputs', 'surfaces.json')))
SB = json.load(open(os.path.join(REPO, 'captures', 'v027', 'slice', 'slice_build.json')))
CD_PATH = os.path.join(HERE, 'v027_compliance.json')
check('v027 compliance document present', os.path.exists(CD_PATH))
CD = json.load(open(CD_PATH)) if os.path.exists(CD_PATH) else {}
check('v027 compliance schema id', CD.get('schema') == 'v027.d4_compliance.v1', str(CD.get('schema')))
check('v027 compliance names this district', CD.get('district') == name and CD.get('owner') == DJ['owner'])


def sha256_of(path):
    return hashlib.sha256(open(path, 'rb').read()).hexdigest()


SRC = {s['role']: s for s in CD.get('sources', [])}
for role, rel in (('spines', 'assets/maps/hk_downtown/plan_v0217/spines.json'),
                  ('surface_contract', 'assets/maps/hk_downtown/plan_v0217/surfaces/surfaces.json'),
                  ('frozen_slice_surfaces', 'captures/v027/w1-overlay/inputs/surfaces.json'),
                  ('frozen_slice_build', 'captures/v027/slice/slice_build.json')):
    want = SRC.get(role, {}).get('sha256') or '-'
    got = sha256_of(os.path.join(REPO, rel))
    check('v027 source digest ' + role, want == got,
          '%s record %s tree %s' % (rel.rsplit('/', 1)[-1], want[:12], got[:12]))
check('v027 frame keeps the 128 m chunk and the 0.1 m datum',
      CD.get('frame', {}).get('chunk_size_m') == 128.0 and CD.get('frame', {}).get('slice_datum_y_m') == 0.1)
check('v027 declares no new street, port or minimap change',
      CD.get('r5_corridor', {}).get('status') == 'staged' and CD.get('r5_corridor', {}).get('bound') is False
      and CD.get('r5_corridor', {}).get('ports_activated') == 0
      and CD.get('r5_corridor', {}).get('minimap_changed') is False)


def pt_poly(p, poly):
    if point_in(p, poly):
        return 0.0
    return min(seg_dist(p, poly[k], poly[(k + 1) % len(poly)])[0] for k in range(len(poly)))


def poly_gap(a, b):
    if any(point_in(p, b) for p in a) or any(point_in(p, a) for p in b):
        return 0.0
    return min([pt_poly(p, b) for p in a] + [pt_poly(p, a) for p in b])


def line_dist(p, controls):
    return min(seg_dist(p, (c[0], c[2]), (n[0], n[2]))[0] for c, n in zip(controls, controls[1:]))


def served_split(a, b, surfs):
    L = math.hypot(b[0] - a[0], b[1] - a[1])
    n = max(2, int(L / 0.5))
    per = {}
    for k in range(n):
        t = (k + 0.5) / n
        p = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
        hits = [s for s in surfs if pt_poly(p, [tuple(q) for q in s['polygon_xz']]) <= 0.06]
        hits.sort(key=lambda s: (s['kind'] != 'sidewalk', s['id']))
        if hits:
            per[hits[0]['id']] = per.get(hits[0]['id'], 0.0) + L / n
    return round(sum(per.values()), 2), (max(per, key=lambda k: (per[k], k)) if per else None)


def served_len(a, b, surfs):
    L = math.hypot(b[0] - a[0], b[1] - a[1])
    n = max(2, int(L / 0.5))
    got = 0.0
    for k in range(n):
        t = (k + 0.5) / n
        p = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
        if any(pt_poly(p, [tuple(q) for q in s['polygon_xz']]) <= 0.06 for s in surfs):
            got += L / n
    return got


def grid_overlap(poly, surfs):
    tot = 0.0
    xs = [p[0] for p in poly]
    zs = [p[1] for p in poly]
    x = min(xs) + 0.5
    while x < max(xs):
        z = min(zs) + 0.5
        while z < max(zs):
            if point_in((x, z), poly) and any(
                    s['kind'] in ('sidewalk', 'carriageway') and s['level'] == 'ground'
                    and point_in((x, z), [tuple(q) for q in s['polygon_xz']]) for s in surfs):
                tot += 1.0
            z += 1.0
        x += 1.0
    return tot


WB = [b for b in SU['blocks'] if b['district'] == name and b['buildable']]
SBY = {}
for s in SU['surfaces']:
    SBY.setdefault(s['block_id'], []).append(s)
FSURF = [s for s in FSL['surfaces'] if ':wan_chai:' in s['id']]
FBLK = [b for b in FSL['blocks'] if b['district'] == name][0]
FPLOT = {p['parcel_id']: [tuple(q) for q in p['polygon_xz']] for p in FBLK['plot_limits']}
FX_NAMES = ('megablock_east', 'workshop_east')
FX_FRONT = {'megablock_east': (2, 'hk026:edge:R5', 'hk026:surface:wan_chai:sidewalk_north'),
            'workshop_east': (0, 'hk026:edge:wan_chai:service_lane_east',
                              'hk026:surface:wan_chai:sidewalk_workshop_front')}
FX_CHUNKS = {'megablock_east': ['hk026:chunk:4,1', 'hk026:chunk:5,1'],
             'workshop_east': ['hk026:chunk:4,1']}

# expected fragments: every contract plot clip, except the two frozen clips that
# sit south of the slice's R5 frontage, which keep the frozen plot instead
EXP = {}
for b in WB:
    for p in b['plot_limits']:
        nm = p['parcel_id'].split(':')[-1]
        poly = [tuple(q) for q in p['polygon_xz']]
        chunk = b['chunks'][0]
        if nm in FX_NAMES and max(q[1] for q in poly) > 140:
            continue
        EXP['%s/%s' % (chunk.split(':')[-1], nm)] = dict(
            chunk=chunk, parcel=p['parcel_id'], poly=poly, block=b['id'], fixture=False)
for nm in FX_NAMES:
    for chunk in FX_CHUNKS[nm]:
        EXP['%s/%s' % (chunk.split(':')[-1], nm)] = dict(
            chunk=chunk, parcel='hk026:parcel:wan_chai:' + nm, poly=FPLOT['hk026:parcel:wan_chai:' + nm],
            block=FBLK['id'], fixture=True)

CD_FR = {r['id']: r for r in CD.get('parcel_fragments', [])}
check('v027 fragment table covers every buildable plot', len(CD_FR) == 10 and set(CD_FR) == set(EXP),
      'missing %s, extra %s' % (sorted(set(EXP) - set(CD_FR)), sorted(set(CD_FR) - set(EXP))))
check('v027 fragment source labels are right',
      all((r['source'] == 'frozen_slice') == EXP[i]['fixture'] for i, r in CD_FR.items()))

bad = []
for i, r in EXP.items():
    got = CD_FR[i]
    poly = [tuple(q) for q in got['plot_limit']]
    if poly != r['poly']:
        bad.append(i + ' plot')
    if abs(area(poly) - got['area_m2']) > 1.0:
        bad.append(i + ' area')
    if not all(inside(q[0], q[1], DJ['footprint']['bounds']) for q in poly):
        bad.append(i + ' footprint')
check('v027 plot limits, areas and footprints recompute', not bad, ', '.join(bad))

bad = []
for i, r in EXP.items():
    got = CD_FR[i]
    f = got['frontage']
    a, b = tuple(f['a']), tuple(f['b'])
    if abs(math.hypot(b[0] - a[0], b[1] - a[1]) - f['length_m']) > 0.01:
        bad.append(i + ' length')
    if r['fixture']:
        fe, street, surf = FX_FRONT[i.split('/')[-1]]
        if f['edge'] != fe or f['street_edge'] != street or f['surface'] != surf:
            bad.append(i + ' fixture frontage')
        mid = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)
        if street in EDGES:
            want = nearest(EDGES[street], mid)[0]
        else:
            ctrl = [c for e in FSL['edges'] if e['id'] == street for c in e['controls_x_y_z_m']]
            want = line_dist(mid, ctrl)
    else:
        mid = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)
        best = (1e9, None)
        for eid in [eid for bid in [r['block']] for eid in
                    [b['used_edge_ids'] for b in SU['blocks'] if b['id'] == bid][0]]:
            d = nearest(EDGES[eid], mid)[0]
            if d < best[0]:
                best = (d, eid)
        want = best[0]
        if f['street_edge'] != best[1]:
            bad.append(i + ' street')
    if abs(want - f['build_to_m']) > 0.02:
        bad.append('%s build-to %.2f vs %.2f' % (i, f['build_to_m'], want))
    # the frontage edge must not be an internal chunk split of the same parcel
    c = [x for x in S['chunks'] if x['id'] == r['chunk']][0]
    x0, z0 = c['coord'][0] * 128, c['coord'][1] * 128
    on_split = (abs(a[0] - b[0]) < 1e-6 and a[0] in (x0, x0 + 128)) or \
               (abs(a[1] - b[1]) < 1e-6 and a[1] in (z0, z0 + 128))
    same = [o for o in EXP.values() if o['parcel'] == r['parcel'] and o['chunk'] != r['chunk']]
    if on_split and same:
        bad.append(i + ' frontage on a chunk split')
check('v027 frontage edges and build-to lines recompute', not bad, ', '.join(bad))

bad = []
for i, r in EXP.items():
    got = CD_FR[i]
    f = got['frontage']
    a, b = tuple(f['a']), tuple(f['b'])
    surfs = [s for s in (FSURF if r['fixture'] else SBY.get(r['block'], []))
             if s['kind'] in ('sidewalk', 'carriageway') and s['level'] == 'ground']
    got_served, got_surface = served_split(a, b, surfs)
    if f['surface'] != got_surface:
        bad.append('%s surface %s vs %s' % (i, f['surface'], got_surface))
    if abs(got_served - f['served_m']) > 0.5:
        bad.append('%s served %.2f vs %.2f' % (i, f['served_m'], got_served))
    if abs(sum(f['blank_runs_m']) - (f['length_m'] - f['served_m'])) > 1.0:
        bad.append(i + ' blank runs')
    want_support = 'footpath' if got_served > 0 else 'ground'
    if got['support']['kind'] != want_support:
        bad.append(i + ' support')
    if got_served > 0 and abs(got['support']['y_m'] - 0.1) > 1e-9:
        bad.append(i + ' support datum')
    if got['recipe'] != [p['recipe'] for p in DJ['parcels'] if p['id'] == r['parcel']][0]:
        bad.append(i + ' recipe')
check('v027 served frontage, blank runs, support and recipe recompute', not bad, ', '.join(bad))

bad = []
for i, r in EXP.items():
    got = CD_FR[i]
    f = got['frontage']
    ov = grid_overlap([tuple(q) for q in got['plot_limit']],
                      FSURF if r['fixture'] else SBY.get(r['block'], []))
    if abs(ov - got['plot_street_overlap']['area_m2']) > 2.0:
        bad.append('%s overlap %.0f vs %.0f' % (i, got['plot_street_overlap']['area_m2'], ov))
    ok_front = f['served_m'] >= 0.5 * f['length_m']
    ok_bto = f['build_to_m'] <= 12.0
    ok_support = got['support']['kind'] == 'footpath' and got['support']['y_m'] == 0.1
    doors = got['doors'] + got['contract_doors']
    ok_doors = all(d['same_level'] for d in doors)
    status = 'compliant' if (ok_front and ok_bto and ok_support and ok_doors) else 'blocked_frontage'
    if ov > 1.0:
        status = 'conflict_plot_over_street'
    if r['fixture'] and ov > 1.0 and all(k == 'sidewalk' for k in got['plot_street_overlap']['kinds']):
        status = 'compliant_fixture_overlay'
    if status != got['status']:
        bad.append('%s %s vs %s' % (i, got['status'], status))
    if bool(got['issues']) == (status == 'compliant'):
        bad.append(i + ' issues')
check('v027 fragment statuses and street overlaps recompute', not bad, ', '.join(bad))

# --- door census
DCON = [d for d in SU['doors'] if ':wan_chai:' in d['id']]
DFRO = [d for d in FSL['doors'] if ':wan_chai:' in d['id']]
DOOR_ROWS = [d for r in CD_FR.values() for d in r['doors'] + r['contract_doors']]
check('v027 door census is 10 contract + 4 frozen',
      len(DCON) == 10 and len(DFRO) == 4 and len(DOOR_ROWS) == 14
      and len(set(d['id'] for d in DOOR_ROWS)) == 14)
check('v027 door ids are exactly the contract and frozen ids',
      set(d['id'] for d in DOOR_ROWS) == set(d['id'] for d in DCON) | set(d['id'] for d in DFRO))
check('v027 every door keeps a same-level threshold or sidewalk chain',
      all(d['same_level'] for d in DOOR_ROWS)
      and CD['door_census']['same_level_threshold_to_sidewalk'] == 14)
bad = []
for d in DOOR_ROWS:
    src = [x for x in (SU['thresholds'] if d['source'] == 'contract' else FSL['thresholds'])
           if x['door_id'] == d['id']]
    sw = SURF_ALL_ID = None
    if src:
        sw = [s for s in SU['surfaces'] + FSL['surfaces'] if s['id'] == src[0]['joins_sidewalk']]
    else:
        sw = [s for s in SU['surfaces'] + FSL['surfaces'] if s['id'] == d['approach']]
    if not sw:
        bad.append(d['id'] + ' no sidewalk')
        continue
    if d['joins_sidewalk'] != sw[0]['id']:
        bad.append(d['id'] + ' sidewalk')
    if sw[0]['level'] != d['level'] or abs(sw[0]['level_y_m'] - d['pos'][1]) > 0.01:
        bad.append(d['id'] + ' level')
check('v027 door socket levels resolve against the contract surfaces', not bad, ', '.join(bad))
check('v027 doors keep the frozen fixture positions and ids',
      sorted((d['id'], tuple(d['pos'])) for d in DFRO) ==
      sorted((d['id'], tuple(d['pos'])) for r in CD_FR.values() for d in r['doors']
             if d['source'] == 'frozen_slice'))
check('v027 contract door ids are unchanged from the surface contract',
      all(any(x['id'] == d['id'] for r in CD_FR.values() for x in r['doors'] + r['contract_doors'])
          for d in DCON))
check('v027 door census in_plot counts recompute',
      CD['door_census']['in_plot'] == len([d for d in DOOR_ROWS if d['in_plot']])
      and CD['door_census']['contract_in_plot'] == len([d for d in DOOR_ROWS
                                                        if d['source'] == 'contract' and d['in_plot']])
      and CD['door_census']['frozen_in_plot'] == len([d for d in DOOR_ROWS
                                                      if d['source'] == 'frozen_slice' and d['in_plot']]))

# --- party walls
bad = []
for i, r in EXP.items():
    got = CD_FR[i]
    for o in EXP.values():
        if o['parcel'] == r['parcel']:
            continue
        for a, b in zip([tuple(q) for q in got['plot_limit']], [tuple(q) for q in got['plot_limit']][1:] + [tuple(q) for q in got['plot_limit']][:1]):
            for c, d in zip(o['poly'], o['poly'][1:] + o['poly'][:1]):
                va = (b[0] - a[0], b[1] - a[1])
                vc = (d[0] - c[0], d[1] - c[1])
                la, lc = math.hypot(*va), math.hypot(*vc)
                if la == 0 or lc == 0 or abs(va[0] * vc[1] - va[1] * vc[0]) / (la * lc) > 0.08:
                    continue
                if poly_gap([a, b], [c, d]) <= 0.6:
                    bad.append('%s/%s' % (i, o['parcel'].split(':')[-1]))
check('v027 no party wall is claimed between distinct parcels',
      not bad and CD['party_walls']['between_distinct_parcels'] == 0
      and all(not r['party_walls'] for r in CD_FR.values()), ', '.join(sorted(set(bad))[:4]))
SPL = CD['party_walls']['intra_parcel_splits']
want_split = [('hk026:parcel:wan_chai:workshop_west', 512.0, 24.0),
              ('hk026:parcel:wan_chai:megablock_east', 640.0, 48.0),
              ('hk026:parcel:wan_chai:megablock_east', 640.0, 12.0),
              ('hk026:parcel:wan_chai:megablock_r3r5', 768.0, 44.0)]
check('v027 intra-parcel chunk splits are exactly the four shared edges',
      len(SPL) == 4 and [(s['parcel'], s['edge_x_m'], s['length_m']) for s in SPL] == want_split)

# --- 20-chunk table
CD_CH = {c['chunk']: c for c in CD.get('chunks', [])}
SPINE_CH = [c for c in S['chunks'] if c['district'] == name]
check('v027 chunk table has the 20 owned chunks', len(CD_CH) == 20 and set(CD_CH) == set(c['id'] for c in SPINE_CH))
bad = []
for c in SPINE_CH:
    row = CD_CH[c['id']]
    if row['coord'] != c['coord'] or row['rect_xz'] != [c['coord'][0] * 128, c['coord'][1] * 128,
                                                        c['coord'][0] * 128 + 128, c['coord'][1] * 128 + 128]:
        bad.append(c['id'] + ' rect')
    fp = [r for r in DJ['footprint']['chunks'] if r['id'] == c['id']][0]
    if row['disposition'] != fp['disposition']:
        bad.append(c['id'] + ' disposition')
    blocks_here = [b['id'] for b in SU['blocks'] if b['district'] == name and c['id'] in b['chunks']]
    if row['block_id'] != (blocks_here[0] if blocks_here else None):
        bad.append(c['id'] + ' block')
    fr = [i for i, r in EXP.items() if r['chunk'] == c['id']]
    if row['contract_fragments'] != fr:
        bad.append(c['id'] + ' fragments')
check('v027 chunk rows mirror the frozen chunk grid and blocks', not bad, ', '.join(bad))


def portion_of(row, chunk_id):
    f = row['frontage']
    if not row['fixture']:
        return f['length_m'], f['served_m']
    c = [x for x in S['chunks'] if x['id'] == chunk_id][0]
    x0, z0 = c['coord'][0] * 128, c['coord'][1] * 128
    x1, z1 = x0 + 128, z0 + 128
    a, b = f['a'], f['b']
    if abs(a[0] - b[0]) < 1e-6:
        lo, hi = sorted((a[1], b[1]))
        lo, hi = max(lo, z0), min(hi, z1)
    else:
        lo, hi = sorted((a[0], b[0]))
        lo, hi = max(lo, x0), min(hi, x1)
    ln = max(0.0, hi - lo)
    return ln, f['served_m'] * (ln / f['length_m'] if f['length_m'] else 0.0)


bad = []
for c in SPINE_CH:
    row = CD_CH[c['id']]
    fr = [CD_FR[i] for i in row['contract_fragments']]
    fl = sum(portion_of(r, c['id'])[0] for r in fr)
    sv = sum(portion_of(r, c['id'])[1] for r in fr)
    if abs(fl - row['frontage_m']) > 0.01 or abs(sv - row['served_m']) > 0.01:
        bad.append(c['id'] + ' frontage')
    if abs(row['blank_m'] - (row['frontage_m'] - row['served_m'])) > 0.01:
        bad.append(c['id'] + ' blank')
    if row['doors_contract'] != sum(1 for r in fr for d in r['doors'] + r['contract_doors']
                                    if d['source'] == 'contract'):
        bad.append(c['id'] + ' doors')
    if row['masses'] != [r for r in DETAIL if r['chunk'] == c['id']][0]['masses']:
        bad.append(c['id'] + ' masses')
    if row['cost'] != [r for r in DETAIL if r['chunk'] == c['id']][0]['cost']:
        bad.append(c['id'] + ' cost')
check('v027 chunk frontage, blank, doors, massing and cost recompute', not bad, ', '.join(bad))

bad = []
for c in SPINE_CH:
    row = CD_CH[c['id']]
    st = [CD_FR[i]['status'] for i in row['contract_fragments']]
    if row['disposition'] == 'excluded':
        want = 'excluded'
    elif not st:
        want = 'no_contract_plot'
    elif any(s == 'conflict_plot_over_street' for s in st):
        want = 'conflict_plot_over_street'
    elif all(s in ('compliant', 'compliant_fixture_overlay') for s in st):
        want = 'compliant'
    elif any(s in ('compliant', 'compliant_fixture_overlay') for s in st):
        want = 'partial'
    else:
        want = 'blocked_frontage'
    if row['status'] != want:
        bad.append('%s %s vs %s' % (c['id'], row['status'], want))
check('v027 chunk compliance statuses recompute', not bad, ', '.join(bad))
counts = {}
for c in SPINE_CH:
    counts[CD_CH[c['id']]['status']] = counts.get(CD_CH[c['id']]['status'], 0) + 1
check('v027 20-chunk status mix is the audited one',
      counts == {'excluded': 6, 'no_contract_plot': 7, 'blocked_frontage': 4,
                 'conflict_plot_over_street': 1, 'partial': 2}, str(counts))

# --- recomputed headline metrics
MEAS = CD['metrics']['measured_v027']
uniq = {}
for r in CD_FR.values():
    uniq[r['parcel'] if r['fixture'] else r['id']] = r
front = sum(r['frontage']['length_m'] for r in uniq.values())
served = sum(r['frontage']['served_m'] for r in uniq.values())
check('v027 buildable frontage recomputes', abs(front - MEAS['buildable_frontage_m']) <= 0.01
      and abs(front - 398.0) <= 0.01, '%.1f vs %.1f' % (front, MEAS['buildable_frontage_m']))
check('v027 served frontage recomputes', abs(served - MEAS['served_frontage_m']) <= 0.01
      and abs(served - 121.5) <= 0.01, '%.1f vs %.1f' % (served, MEAS['served_frontage_m']))
check('v027 served percentage recomputes', abs(100.0 * served / front - MEAS['served_pct']) <= 0.01,
      '%.2f vs %.2f' % (100.0 * served / front, MEAS['served_pct']))
check('v027 blank frontage recomputes', abs((front - served) - MEAS['blank_frontage_m']) <= 0.01,
      '%.1f' % (front - served))
blank = max((max(r['frontage']['blank_runs_m']) if r['frontage']['blank_runs_m'] else 0.0, i)
            for i, r in CD_FR.items())
check('v027 longest blank run recomputes', abs(blank[0] - MEAS['longest_blank_run_m']) <= 0.01
      and blank[1] == MEAS['longest_blank_fragment'], '%s %.1f' % (blank[1], blank[0]))
check('v027 fallback count recomputes',
      MEAS['fallback_fragments'] == len([r for r in CD_FR.values() if r['frontage']['served_m'] <= 0.0]) == 6)
check('v027 level changes and silhouettes recompute',
      MEAS['playable_level_changes'] == 1 and len(links) == 1
      and MEAS['distinct_silhouettes'] == len(sil_after), '%d' % len(sil_after))
check('v027 cost roll-up recomputes',
      CD['cost']['totals']['high_tris'] == sum(r['cost']['high_tris'] for r in DETAIL)
      and CD['cost']['totals']['hlod_tris'] == sum(r['cost']['hlod_tris'] for r in DETAIL)
      and CD['cost']['totals']['signs'] == sum(r['cost']['signs'] for r in DETAIL)
      and len(CD['cost']['per_chunk']) == 20)
check('v027 valley stays 10,608 m2 and unbridged',
      CD['valley']['area_m2'] == 10608.0 and CD['valley']['bridged'] is False
      and abs(area([tuple(q) for q in valley[0]['polygon_xz']]) - 10608.0) <= 1.0)

# --- R5 corridor deltas
R5 = CD['r5_corridor']
bad = []
for cid, want in (('hk026:chunk:4,1', 720), ('hk026:chunk:5,1', 382)):
    row = [r for r in R5['contract_plot_over_slice_corridor'] if r['chunk'] == cid][0]
    got = grid_overlap([tuple(q) for q in row['contract_plot_limit']], FSURF)
    if abs(got - want) > 2.0 or row['slice_surface_overlap_m2'] != want:
        bad.append('%s %.0f vs %d' % (cid, got, want))
check('v027 contract clips over the slice R5 corridor recompute', not bad, ', '.join(bad))
bad = []
for r in R5['fixture_plot_over_folded_contract']:
    blk = 'hk026:block:wan_chai:' + ('4_1' if r['chunk'].endswith('4,1') else '5_1')
    got = grid_overlap(FPLOT[r['parcel']], SBY.get(blk, []))
    if abs(got - r['folded_contract_overlap_m2']) > 2.0:
        bad.append('%s %s %.0f vs %.0f' % (r['chunk'], r['parcel'].split(':')[-1], got,
                                           r['folded_contract_overlap_m2']))
check('v027 fixture plot over the folded R5 band recomputes', not bad, ', '.join(bad))
check('v027 fixture plots are the frozen slice plots',
      [tuple(q) for q in CD_FR['4,1/megablock_east']['plot_limit']] == FPLOT['hk026:parcel:wan_chai:megablock_east']
      and [tuple(q) for q in CD_FR['5,1/megablock_east']['plot_limit']] == FPLOT['hk026:parcel:wan_chai:megablock_east']
      and [tuple(q) for q in CD_FR['4,1/workshop_east']['plot_limit']] == FPLOT['hk026:parcel:wan_chai:workshop_east'])
check('v027 frozen slice lists the two parcels, four doors and both chunks',
      len(CD['frozen_slice']['parcels']) == 2
      and sorted(d['id'] for d in CD['frozen_slice']['doors']) == sorted(d['id'] for d in DFRO)
      and CD['frozen_slice']['chunks'] == ['hk026:chunk:%d,%d' % tuple(c) for c in SB['slice']['chunks']] and
      CD['frozen_slice']['id'] == SB['slice']['id'])

# --- district.json integration
check('district points at the compliance document',
      DJ.get('v027', {}).get('compliance') == 'v027_compliance.json'
      and DJ['v027']['schema'] == CD['schema'])
bad = []
for p in DJ['parcels']:
    v = p.get('v027')
    if not v:
        bad.append(p['id'] + ' missing')
        continue
    if not set(v['compliance_refs']) <= set(CD_FR) or not v['compliance_refs']:
        bad.append(p['id'] + ' refs')
    if not v['frontage_on_ground']:
        bad.append(p['id'] + ' ground frontage')
    if not v['door_sockets']['contract'] and not v['door_sockets']['fixture']:
        bad.append(p['id'] + ' doors')
    if v['status'] not in ('compliant', 'compliant_fixture_overlay', 'blocked_frontage',
                           'conflict_plot_over_street'):
        bad.append(p['id'] + ' status')
check('every district parcel carries a v027 contract summary', not bad, ', '.join(bad))
bad = []
for r in DJ['chunk_detail']:
    c = CD_CH[r['chunk']]
    if 'contract' not in r:
        bad.append(r['chunk'] + ' missing')
        continue
    if (r['contract']['parcels'] != c['contract_fragments'] or r['contract']['status'] != c['status']
            or r['contract']['frontage_m'] != c['frontage_m'] or r['contract']['served_m'] != c['served_m']):
        bad.append(r['chunk'])
check('every chunk row carries its contract fragment set', not bad, ', '.join(bad))
lk = links[0]
check('the valley link points at the canonical frozen doors',
      lk['from_door'] == 'hk026:door:wan_chai:workshop_east:upper'
      and lk['to_door'] == 'hk026:door:wan_chai:megablock_east:south_upper'
      and lk['legacy_from_door'] == 'wc:door:workshop_east:upper'
      and lk['legacy_to_door'] == 'wc:door:megablock_east:south-upper'
      and tuple(lk['from_pos']) == (620.0, 7.0, 164.0) and tuple(lk['to_pos']) == (648.0, 7.0, 160.0))
MV = DJ.get('metrics_v027', {})
check('district metrics_v027 copy the measured values',
      MV.get('buildable_frontage_m') == MEAS['buildable_frontage_m']
      and MV.get('served_frontage_m') == MEAS['served_frontage_m']
      and MV.get('served_pct') == MEAS['served_pct']
      and MV.get('longest_blank_run_m') == MEAS['longest_blank_run_m']
      and MV.get('fallback_fragments') == MEAS['fallback_fragments']
      and MV.get('contract_doors') == 10 and MV.get('frozen_doors') == 4
      and MV.get('valley_area_m2') == 10608.0)
BL = CD.get('blockers', [])
check('v027 blockers are recorded with owners and handovers',
      len(BL) == 10 and len(set(b['id'] for b in BL)) == 10
      and all(b.get('owner') and b.get('handover') and b.get('evidence') for b in BL)
      and DJ['v027']['blockers'] == [b['id'] for b in BL])
check('v027 gate is the minimal gate, no release and no tag',
      DJ['v027']['gate'] == {'plan_validator': 'pass', 'exporter_check': 'pass', 'verify': 'pass',
                             'gate_release': 'skipped', 'tag': 'none'}
      and CD.get('gate', {}).get('tag') == 'none')
check('R5 stays staged in the district copy',
      DJ['v027']['r5_corridor']['status'] == 'staged'
      and DJ['v027']['r5_corridor']['ports_activated'] == 0
      and DJ['v027']['r5_corridor']['minimap_changed'] is False
      and not any('R5' in p['id'] for p in DJ['ports']))

# ---------------------------------------------------------------- reference protocol
ref = DJ.get('reference', {})
schema_files = {f['path']: f for f in SCHEMA['reference_protocol']['files']}
check('kickoff reference is the assigned D4 look', ref.get('filename') == 'target_look/targetlook3.tiff' and
      ref.get('sha256') == schema_files['target_look/targetlook3.tiff']['sha256'])
hand = ref.get('handoff', {})
check('handoff reference repeats the protocol record',
      hand.get('filename') == ref.get('filename') and hand.get('sha256') == ref.get('sha256') and
      all(k in hand for k in ('visible_fact', 'inference', 'design_or_test', 'camera_pose')))

print('')
print('%s: %d checks, %d failed' % (DISTRICT, COUNT[0], len(FAILS)))
if FAILS:
    print('failed: ' + ', '.join(FAILS))
sys.exit(1 if FAILS else 0)
