#!/usr/bin/env python3
"""Contract-gate checks for one hk_downtown district submission (stdlib only).

Recomputes everything from the frozen plan_v0217 graph: footprint and chunk count,
parcel areas and corridor clearances, profile grades against schema limits, both
port samples with both-side crossing tests, and the greybox route stations.
Exit 0 = all checks pass, 1 = at least one failure.
"""
import hashlib, json, math, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
DISTRICT = os.path.basename(HERE)
PLAN = os.path.abspath(os.path.join(HERE, '..', '..'))
S = json.load(open(os.path.join(PLAN, 'spines.json')))
P = json.load(open(os.path.join(PLAN, 'ports.json')))
SCHEMA = json.load(open(os.path.join(PLAN, 'schema.json')))
SURF = json.load(open(os.path.join(PLAN, 'surfaces', 'surfaces.json')))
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
          'pos/tangent/yaw/grade/width equal ports.json' if geo == live_geo else 'pos/tangent/yaw/grade/width differ from ports.json')
    check('F2 port width copy %s' % pid, pr.get('width_m') == live.get('clear_width_m'),
          '%s vs %s' % (pr.get('width_m'), live.get('clear_width_m')))
check('ports.json is revision 2 frozen at 2026-12-16',
      P.get('revision', {}).get('number') == 2 and P.get('revision', {}).get('frozen_at') == '2026-12-16')
touching = [p for p in P['ports'] if p['owner_district'] == name or name in p['affected_districts']]
check('nine frozen seams touch admiralty', len(touching) == 9,
      ', '.join(p['id'].split(':')[-1] for p in touching))
bp = {r['port']: r for r in DJ.get('border_ports', [])}
bad = [p['id'] for p in touching if p['id'] not in bp or bp[p['id']]['pos'] != p['pos']]
check('every frozen seam (road + walk) keeps its byte-identical position', not bad, ', '.join(bad))

# ---------------------------------------------------------------- 8-chunk detail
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
check('all 8 chunks detailed', len(DETAIL) == 8 and set(r['chunk'] for r in DETAIL) == chunk_ids,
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
    got = dict(high_tris=high, hlod_tris=hlod, high_batches=min(12, len(mats)) if row['masses'] else 0, signs=signs)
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
tot = DJ['detail_cost']['district_total']
check('district total recomputes',
      tot['masses'] == sum(r['masses'] for r in DETAIL) and
      tot['high_tris'] == sum(r['cost']['high_tris'] for r in DETAIL) and
      tot['hlod_tris'] == sum(r['cost']['hlod_tris'] for r in DETAIL) and
      tot['signs'] == sum(r['cost']['signs'] for r in DETAIL) and
      tot['doors'] == sum(r['doors'] for r in DETAIL), str(tot))

# ---------------------------------------------------------------- X1 three distinct supports
x1 = DJ.get('x1', {})
check('X1 crossing id is the frozen record', x1.get('crossing_id') == 'hk026:crossing:X1')
check('X1 records three supports', len(x1.get('levels', [])) == 3)
lev = {l['support_id']: l for l in x1.get('levels', [])}
check('X1 support ids are distinct', len(lev) == 3 and set(lev) ==
      {'hk026:edge:x1_freight', 'hk026:edge:P1', 'hk026:edge:U1'}, ', '.join(sorted(lev)))
for sid, top in (('hk026:edge:x1_freight', 0.1), ('hk026:edge:P1', 7.1), ('hk026:edge:U1', 14.1)):
    check('X1 %s top is %s m' % (sid.split(':')[-1], top), lev[sid]['top_y_m'] == top, str(lev[sid]['top_y_m']))
for sid in ('hk026:edge:P1', 'hk026:edge:U1'):
    l = lev[sid]
    check('X1 %s underside recomputes' % sid.split(':')[-1],
          abs(l['underside_y_m'] - (l['top_y_m'] - l['thickness_m'])) <= 1e-9,
          '%.2f - %.2f' % (l['top_y_m'], l['thickness_m']))
cl = {c['under'] + '>' + c['over']: c for c in x1.get('clearances', [])}
check('X1 records three clearances', len(cl) == 3, ', '.join(sorted(cl)))
for under, over, expect, req in (
        ('hk026:edge:P1', 'hk026:edge:x1_freight', 6.35, 'vehicle'),
        ('hk026:edge:U1', 'hk026:edge:P1', 5.80, 'pedestrian'),
        ('hk026:edge:U1', 'hk026:edge:x1_freight', 12.80, 'clear_volume')):
    key = under + '>' + over
    c = cl[key]
    got = lev[under]['underside_y_m'] - lev[over]['top_y_m']
    check('X1 clearance %s recomputes to %.2f m' % (key.split(':')[-1], expect),
          abs(got - expect) <= 1e-9 and abs(c['clear_m'] - expect) <= 1e-9 and c['requirement'] == req,
          '%.4f vs %.2f' % (got, expect))
    floor = LIM['min_vehicle_clearance_m'] if req in ('vehicle', 'clear_volume') else LIM['min_pedestrian_clearance_m']
    check('X1 clearance %s meets %.1f m' % (key.split(':')[-1], floor), expect >= floor, '%.2f' % expect)
check('X1 has no implicit turn', x1.get('no_implicit_turn') is True)
for ll in x1.get('level_links', []):
    e = EDGES.get(ll['edge_id'])
    check('X1 level link is a frozen edge %s' % ll['edge_id'].split(':')[-1], e is not None)
    if e:
        check('X1 level link mode matches %s' % ll['edge_id'].split(':')[-1], e['mode'] == ll['mode'],
              '%s vs %s' % (e['mode'], ll['mode']))
        check('X1 level link mask matches %s' % ll['edge_id'].split(':')[-1],
              e['traversal_mask'] == ll['traversal_mask'], str(ll['traversal_mask']))
check('X1 level links are exactly the four declared stairs/ramps',
      set(ll['edge_id'] for ll in x1.get('level_links', [])) ==
      {'hk026:edge:p1_stair_west', 'hk026:edge:p1_stair_east',
       'hk026:edge:u1_ramp_west', 'hk026:edge:u1_ramp_east'})

# ---------------------------------------------------------------- arcade link and two podium entrances
links = DJ.get('links', [])
check('exactly one proposed arcade link', len(links) == 1, '%d' % len(links))
if links:
    l = links[0]
    run = math.hypot(l['to_pos'][0] - l['from_pos'][0], l['to_pos'][2] - l['from_pos'][2])
    check('arcade link run matches its two ends', abs(run - l['run_m']) <= 0.1, '%.3f vs %.3f' % (run, l['run_m']))
    check('arcade link width meets the walk minimum', l['clear_width_m'] >= LIM['min_clear_width_m']['walk'],
          '%.2f' % l['clear_width_m'])
    check('arcade link clears the freight datum', l['clear_below_m'] >= LIM['min_pedestrian_clearance_m'],
          '%.2f' % l['clear_below_m'])
    check('arcade link is an edge with a pedestrian mask',
          l['traversal_mask'] == ['pedestrian'] and l['mode'] == 'walk')
ents = DJ.get('podium_entrances', [])
check('two podium entrances are declared', len(ents) == 2, '%d' % len(ents))
lvls = sorted(e['level'] for e in ents)
check('one entrance is at the arcade and one at grade', lvls == ['arcade', 'ground'], str(lvls))
check('both podium entrances are reachable', all(e.get('reachable') is True for e in ents))
door_ids = set(e['id'] for e in ents) | set(e['id'] for e in DJ.get('door_sockets', []))
if links:
    check('arcade link joins two declared doors',
          links[0]['from_door'] in door_ids and links[0]['to_door'] in door_ids,
          '%s / %s' % (links[0]['from_door'], links[0]['to_door']))
    arc = [e for e in ents if e['level'] == 'arcade'][0]
    check('arcade door sits at the link landing', arc['pos'] == links[0]['to_pos'], str(arc['pos']))
grade = [e for e in ents if e['level'] == 'ground'][0]
gd, _ = nearest(EDGES['hk026:edge:x1_freight'], (grade['pos'][0], grade['pos'][2]))
check('grade door reaches the x1_freight footway',
      gd <= EDGES['hk026:edge:x1_freight']['width_m'] / 2 + 3.0, '%.2f m' % gd)

# ---------------------------------------------------------------- drive route and walk level links
def chord_checks(label, route):
    pts_r = route['points_xz']; st_r = route['stations_m']; lv_r = route['levels_m']
    check('%s counts agree' % label, len(pts_r) == len(st_r) == len(lv_r))
    rec = [0.0]
    for a, b in zip(pts_r, pts_r[1:]):
        rec.append(rec[-1] + math.hypot(b[0] - a[0], b[1] - a[1]))
    check('%s stations equal measured distances' % label,
          max(abs(x - y) for x, y in zip(st_r, rec)) <= 0.15,
          'max delta %.3f' % max(abs(x - y) for x, y in zip(st_r, rec)))
    out_r = [i for i, p in enumerate(pts_r) if not inside(p[0], p[1], DJ['footprint']['bounds'])]
    check('%s inside footprint' % label, not out_r, str(out_r))
    check('%s station poses present' % label, len(route['station_poses']) == len(pts_r))

dr = DJ.get('drive_route', {})
chord_checks('U1 drive route', dr)
check('U1 drive stays on the +14.1 m deck', all(v == 14.1 for v in dr.get('levels_m', [])), str(set(dr.get('levels_m', []))))
xi = [i for i, p in enumerate(dr.get('points_xz', [])) if p == [236, 96]]
check('U1 drive cross X1 at (236,96) on the upper deck', bool(xi) and dr['levels_m'][xi[0]] == 14.1)
check('U1 drive route has no level change',
      all(a == b for a, b in zip(dr.get('levels_m', []), dr.get('levels_m', [])[1:])))
walk_lv = DJ['route']['levels_m']
check('walk route changes level exactly at the two stairs',
      sum(1 for a, b in zip(walk_lv, walk_lv[1:]) if a != b) == 2, str(walk_lv))
for leg in DJ['route']['legs']:
    t = leg['traversal']
    if t.startswith('stair:') or t.startswith('ramp:'):
        eid = 'hk026:edge:' + t.split(':', 1)[1]
        check('walk leg %s is a frozen %s edge' % (t, t.split(':')[0]), eid in EDGES)

# ---------------------------------------------------------------- pose manifest, route replay, cost table
REPO = os.path.abspath(os.path.join(HERE, '..', '..', '..', '..', '..', '..'))
CAP = os.path.join(REPO, 'captures', 'v026', 'admiralty')
pm_path = os.path.join(CAP, 'pose_manifest.json')
check('pose manifest present', os.path.exists(pm_path))
if os.path.exists(pm_path):
    PM = json.load(open(pm_path))
    ids = set(p['id'] for p in PM['poses'])
    need = {'P0_kickoff_reference', 'P1_shaded_to_sunlit', 'P2_reverse_service',
            'P3_pedestrian_height_walkthrough', 'P4_signs_on', 'P5_signs_off',
            'P6_lower_crossing_view', 'P7_upper_arcade_view', 'P8_u1_drive_start',
            'P9_u1_x1_crossing', 'P10_u1_east_approach'}
    check('precision, playable and drive pose ids present', need <= ids, ', '.join(sorted(need - ids)))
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
    check('U1 drive start is environment-skipped',
          [p for p in PM['poses'] if p['id'] == 'P8_u1_drive_start'][0]['status'] == 'environment_skipped')
    for f in ('precision_shaded_to_sunlit.png', 'precision_reverse_service.png',
              'precision_walkthrough.png', 'precision_signs_on.png', 'precision_signs_off.png'):
        check('precision capture present ' + f, os.path.exists(os.path.join(CAP, f)))

rp_path = os.path.join(CAP, 'route_replay.json')
check('route replay present', os.path.exists(rp_path))
if os.path.exists(rp_path):
    RR = json.load(open(rp_path))
    check('route replay has the walk and drive routes',
          set(RR.get('routes', {})) == {'d3_x1_walk_loop', 'd3_u1_drive'}, str(set(RR.get('routes', {}))))
    check('route replay walk crosses the +7.1 m level change',
          RR['checks']['walk_level_change_count'] >= 2)
    check('route replay drive stays at +14.1 m',
          RR['checks']['drive_levels'] == [14.1])
    check('route replay recomputes distances',
          RR['checks']['distance_recomputed_max_delta_m'] <= 0.15,
          '%.4f m' % RR['checks']['distance_recomputed_max_delta_m'])

ct_path = os.path.join(CAP, 'cost_table.json')
check('cost table present', os.path.exists(ct_path))
if os.path.exists(ct_path):
    CT = json.load(open(ct_path))
    check('cost table has 8 rows', len(CT['per_chunk']) == 8)
    cmap = {r['chunk']: r for r in CT['per_chunk']}
    check('cost table matches district detail',
          all(cmap[r['chunk']]['high_tris'] == r['cost']['high_tris'] and
              cmap[r['chunk']]['hlod_tris'] == r['cost']['hlod_tris'] and
              cmap[r['chunk']]['high_batches'] == r['cost']['high_batches'] for r in DETAIL))

diff_path = os.path.join(CAP, 'port_signature.diff')
check('port signature diff present', os.path.exists(diff_path))
if os.path.exists(diff_path):
    check('port signature diff records status/signed_by', 'status =' in open(diff_path).read())

# ---------------------------------------------------------------- reference protocol
ref = DJ.get('reference', {})
schema_files = {f['path']: f for f in SCHEMA['reference_protocol']['files']}
check('kickoff reference is the assigned D3 look', ref.get('filename') == 'target_look/targetlook2.tiff' and
      ref.get('sha256') == schema_files['target_look/targetlook2.tiff']['sha256'])
hand = ref.get('handoff', {})
check('handoff reference repeats the protocol record',
      hand.get('filename') == ref.get('filename') and hand.get('sha256') == ref.get('sha256') and
      all(k in hand for k in ('visible_fact', 'inference', 'design_or_test', 'camera_pose')))
mood = ref.get('mood_reference', {})
check('city_plan.png is recorded as mood only',
      mood.get('sha256') == schema_files['target_look/city_plan.png']['sha256'] and
      mood.get('authoritative_plan') is False and 'mood_reference_only' in mood.get('usage', ''))

# ---------------------------------------------------------------- v0.2.7 Wave 2 compliance
REPO = os.path.abspath(os.path.join(HERE, '..', '..', '..', '..', '..', '..'))
V = DJ.get('v027', {})
SURF_BY_ID = {s['id']: s for s in SURF['surfaces']}
D3_BLOCKS = {b['id']: b for b in SURF['blocks'] if b['id'].startswith('hk026:block:admiralty:')}
D3_SURFS = [s for s in SURF['surfaces'] if s['block_id'] in D3_BLOCKS]
CHUNK_IDS = [c['id'] for c in DJ['footprint']['chunks']]


def canon_sha(obj):
    return hashlib.sha256(json.dumps(obj, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def file_sha(path):
    h = hashlib.sha256()
    h.update(open(path, 'rb').read())
    return h.hexdigest()


def on_boundary(p, poly, tol=0.06):
    d = min(seg_dist(p, a, b)[0] for a, b in zip(poly, poly[1:] + poly[:1]))
    return d <= tol


def nearest_surface(p, kinds):
    best = None
    for s in D3_SURFS:
        if s['kind'] not in kinds:
            continue
        d = min(seg_dist(p, a, b)[0] for a, b in zip(s['polygon_xz'], s['polygon_xz'][1:] + s['polygon_xz'][:1]))
        if best is None or d < best[0]:
            best = (d, s)
    return best


check('v027 compliance block present', V.get('wave') == 'v0.2.7 Wave 2', str(V.get('wave')))
check('v027 branch and base recorded', V.get('branch') == 'v027/w2-d3-admiralty'
      and V.get('base_commit') == 'f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3',
      '%s <- %s' % (V.get('branch'), V.get('base_commit')))
sc = V.get('surface_contract', {})
check('v027 surface contract is the A1 revision',
      sc.get('revision') == SURF['contract_revision'] and sc.get('blocks') == len(D3_BLOCKS)
      and sc.get('surfaces') == len(D3_SURFS) and sc.get('fallback_cells') == 0,
      'rev %s, %s blocks, %s surfaces' % (sc.get('revision'), sc.get('blocks'), sc.get('surfaces')))
check('A1 publishes seven D3 thresholds and seven ground doors',
      sc.get('thresholds') == 7 and sc.get('doors') == 7,
      '%s / %s' % (sc.get('thresholds'), sc.get('doors')))

parcels = DJ['parcels']
parcel_by_id = {p['id']: p for p in parcels}
pcomp = V.get('parcel_compliance', [])
check('every authored parcel has one compliance row',
      len(pcomp) == len(parcels) and {r['parcel_id'] for r in pcomp} == set(parcel_by_id),
      '%d rows' % len(pcomp))
bands = V.get('frontage_bands', [])
band_by_id = {b['id']: b for b in bands}
sockets = V.get('door_sockets', [])
socket_by_id = {d['id']: d for d in sockets}
check('frontage bands are unique', len(band_by_id) == len(bands), '%d bands' % len(bands))
check('door sockets are unique', len(socket_by_id) == len(sockets), '%d sockets' % len(sockets))

for row in pcomp:
    p = parcel_by_id[row['parcel_id']]
    poly = [tuple(q) for q in p['polygon_xz']]
    check('parcel support deck named ' + row['parcel_id'].split(':')[-1],
          row['support']['level'] == 'ground' and row['support']['y_m'] == 0.1)
    check('parcel recipe is a W3 kit id ' + row['parcel_id'].split(':')[-1],
          row['recipe'] in COST_MODEL, str(row['recipe']))
    mine = [band_by_id[b] for b in row['frontage_bands']]
    check('parcel has a frontage band ' + row['parcel_id'].split(':')[-1], bool(mine))
    for b in mine:
        tag = row['parcel_id'].split(':')[-1] + '/' + b['id'].split(':')[-1]
        check('band length recomputes ' + tag,
              abs(math.hypot(b['band_xz'][1][0] - b['band_xz'][0][0],
                             b['band_xz'][1][1] - b['band_xz'][0][1]) - b['length_m']) <= 0.01,
              str(b['length_m']))
        mid = ((b['band_xz'][0][0] + b['band_xz'][1][0]) / 2,
               (b['band_xz'][0][1] + b['band_xz'][1][1]) / 2)
        check('band edge lies on the parcel face ' + tag, on_boundary(mid, poly))
        check('band names its deck ' + tag, b.get('deck') in ('ground', 'arcade', 'upper')
              and isinstance(b.get('deck_y_m'), (int, float)), str(b.get('deck')))
        check('band build-to is zero offset ' + tag, b.get('build_to_offset_m') == 0.0)
        check('band is eligible and served ' + tag, b.get('eligible') is True and b.get('served') is True)
        check('band has a door or contract entrance ' + tag,
              bool(b.get('door_socket_ids')) or bool(b.get('contract_door_ids')))
        check('band after served length equals its length ' + tag,
              abs(b['after']['served_m'] - b['length_m']) <= 0.01)
        check('band after fallback and wrong-level are zero ' + tag,
              b['after']['fallback_m'] == 0.0 and b['after']['wrong_level_m'] == 0.0)
        if b['deck'] == 'ground':
            sw = SURF_BY_ID.get(b['sidewalk_surface_id'])
            check('band sidewalk is a real owned A1 surface ' + tag,
                  sw is not None and sw['kind'] == 'sidewalk' and sw['level_y_m'] == b['deck_y_m'],
                  str(b['sidewalk_surface_id']))
        else:
            check('arcade band uses the declared link/P1 landing ' + tag,
                  b['sidewalk_surface_id'] == 'hk026:link:adm_p1_east_arcade'
                  and b['deck_y_m'] == 7.1)
    got = [d['id'] for d in sockets if d['parcel_id'] == row['parcel_id']]
    check('parcel door sockets match its door count ' + row['parcel_id'].split(':')[-1],
          len(got) == p['doors'], '%d sockets vs %d doors' % (len(got), p['doors']))
    check('parcel compliance row declares pass ' + row['parcel_id'].split(':')[-1],
          row['compliance'] == 'pass')
    pw = row['party_walls']
    check('party-wall audit recorded ' + row['parcel_id'].split(':')[-1],
          pw['shared_walls'] == 0 and pw['status'] == 'detached'
          and isinstance(pw.get('nearest_gap_m'), (int, float)), str(pw))

for d in sockets:
    tag = d['id'].split(':')[-1]
    check('door socket names its deck ' + tag, d.get('deck') in ('ground', 'arcade', 'upper')
          and isinstance(d.get('deck_y_m'), (int, float)))
    check('door socket is same-level ' + tag, d.get('same_level') is True and d.get('level_change') is None)
    check('door socket has a same-level sidewalk ' + tag, d.get('sidewalk_surface_id') is not None
          and d['sidewalk_deck'] == d['deck'] and d['sidewalk_y_m'] == d['deck_y_m'])
    if d.get('parcel_id'):
        check('authored door socket is on the parcel face ' + tag, d['on_parcel_face'] is True)
        b = band_by_id[d['band_id']]
        if d['deck'] == 'ground':
            check('authored door socket lies on its band ' + tag,
                  on_boundary((d['pos'][0], d['pos'][2]), [tuple(q) for q in b['band_xz']], 0.6))
        else:
            check('arcade door socket sits on the link landing ' + tag, d['pos'] == [306.0, 7.1, 132.0])

check('27 door sockets cover 18 authored + 9 generic doors',
      len(sockets) == 27 and sum(1 for d in sockets if d['parcel_id']) == 18
      and sum(1 for d in sockets if not d['parcel_id']) == 9)
check('every door socket is same-level', all(d['same_level'] for d in sockets))
check('every door socket names a deck', all(d['deck'] in ('ground', 'arcade', 'upper') for d in sockets))
check('exactly one arcade door socket',
      [d['id'] for d in sockets if d['deck'] == 'arcade'] == ['adm:door:rounded_tower:arcade'])

chunks = V.get('chunk_compliance', [])
check('all 8 chunks have one compliance row',
      len(chunks) == 8 and {c['chunk'] for c in chunks} == set(CHUNK_IDS), '%d rows' % len(chunks))
generic_bands = V.get('generic_frontage_bands', [])
for c in chunks:
    tag = c['chunk'].split(':')[-1]
    check('chunk names a real A1 block ' + tag,
          c['surface_block_id'] in D3_BLOCKS, str(c['surface_block_id']))
    if c['surface_block_id'] in D3_BLOCKS:
        block = D3_BLOCKS[c['surface_block_id']]
        expect = sum(1 for s in SURF['surfaces'] if s['block_id'] == block['id'])
        check('chunk surface count matches A1 ' + tag, c['surface_count'] == expect,
              '%d vs %d' % (c['surface_count'], expect))
        check('chunk support levels named ' + tag, 'ground' in c['support_levels'])
    check('chunk recipes are W3 kit ids ' + tag,
          all(r in COST_MODEL for r in c['recipes']), str(c['recipes']))
    sock = [d for d in sockets if d['chunk'] == c['chunk']]
    check('chunk door sockets equal its door count ' + tag, len(sock) == c['doors'],
          '%d vs %d' % (len(sock), c['doors']))
    check('chunk door sockets are same-level ' + tag,
          c['same_level_door_sockets'] == c['doors'] == len(sock))
    own = [b for b in bands
           if math.floor((b['band_xz'][0][0] + b['band_xz'][1][0]) / 2 / 128) == c['coord'][0]
           and math.floor((b['band_xz'][0][1] + b['band_xz'][1][1]) / 2 / 128) == c['coord'][1]]
    gen = [b for b in generic_bands if b['chunk'] == c['chunk']]
    check('chunk eligible frontage recomputes ' + tag,
          abs(c['eligible_frontage_m'] - sum(b['length_m'] for b in own + gen)) <= 0.02,
          '%.2f' % c['eligible_frontage_m'])
    check('chunk served frontage recomputes ' + tag,
          abs(c['served_frontage_m'] - sum(b['length_m'] for b in own + gen if b['served'])) <= 0.02)
    check('chunk blank runs are zero after ' + tag, c['blank_runs'] == 0)
    check('chunk wrong-level samples are zero after ' + tag, c['wrong_level_samples_after'] == 0)
    check('chunk fallback cells are zero after ' + tag, c['fallback_cells_after'] == 0)
    if c['chunk'] in ('hk026:chunk:1,-2', 'hk026:chunk:1,0'):
        check('A1 buildable=false conflict recorded ' + tag,
              'a1_buildable_false_conflicts_with_reworked_massing' in c['flags'])

fa = V['walk_audit']['frontage']
check('authored frontage eligible recomputes',
      abs(fa['eligible_authored_m'] - sum(b['length_m'] for b in bands)) <= 0.02,
      '%.2f' % fa['eligible_authored_m'])
check('before served frontage is zero', fa['before_served_m'] == 0.0)
check('after served frontage recomputes',
      abs(fa['after_served_m'] - sum(b['after']['served_m'] for b in bands)) <= 0.02,
      '%.2f' % fa['after_served_m'])
check('before blank runs recompute', fa['before_blank_runs'] == sum(1 for b in bands if b['before']['served_m'] == 0.0))
check('after blank runs and longest blank are zero', fa['after_blank_runs'] == 0 and fa['after_longest_blank_m'] == 0.0)
check('before longest blank recomputes', abs(fa['before_longest_blank_m'] - max(b['length_m'] for b in bands)) <= 0.02)
check('external walk frontage baseline is recorded',
      fa['external_walk_buildable_frontage_m'] == 3584.0 and abs(fa['external_walk_served_pct'] - 22.04) <= 0.01)

# Fallback: external before value must equal the W0 walk metric; after recomputes zero.
walks_path = os.path.join(REPO, 'captures', 'v027', 'walks', 'walk_metrics.json')
WM = json.load(open(walks_path))
wa = {w['district']: w for w in WM['walks']}['admiralty']
check('fallback before matches the W0 walk audit',
      abs(V['walk_audit']['fallback']['before_pct'] - wa['surface_coverage']['fallback_pct']) <= 0.01
      and V['walk_audit']['fallback']['before_cells'] == wa['surface_coverage']['cells_1m'],
      '%.2f%% / %d cells' % (wa['surface_coverage']['fallback_pct'], wa['surface_coverage']['cells_1m']))


def resample_xz(pts, step=2.0):
    out, distance, nxt = [], 0.0, 0.0
    for a, b in zip(pts, pts[1:]):
        L = math.hypot(b[0] - a[0], b[1] - a[1])
        if L < 1e-9:
            continue
        while nxt <= distance + L + 1e-9:
            t = max(0.0, min(1.0, (nxt - distance) / L))
            out.append((a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, nxt))
            nxt += step
        distance += L
    return out


def d3_covered(x, z):
    return any(point_in((x, z), s['polygon_xz']) for s in D3_SURFS)


route_pts = DJ['route']['points_xz']
route_samples = resample_xz(route_pts, 2.0)
fallback_cells = 0
for i, (x, z, _s) in enumerate(route_samples):
    j = min(i + 1, len(route_samples) - 1)
    dx, dz = route_samples[j][0] - x, route_samples[j][1] - z
    L = math.hypot(dx, dz) or 1.0
    nx, nz = -dz / L, dx / L
    for off in (-4, -3, -2, -1, 0, 1, 2, 3, 4):
        if not d3_covered(x + nx * off, z + nz * off):
            fallback_cells += 1
check('fallback after recomputes to zero on the D3 walk',
      fallback_cells == 0 and V['walk_audit']['fallback']['after_pct'] == 0.0,
      '%d uncovered cells' % fallback_cells)

# Wrong-level: reproduce the legacy 113 and prove the deck-aware path is zero.
WALK = json.load(open(os.path.join(REPO, 'captures', 'v027', 'walks', 'd3_admiralty_arcade_deck.json')))
node_by_id = {n['id']: n for n in MM['nodes']}
lane_segments = []
for lane in MM['lanes']:
    pts = [(p[0], p[2], p[1]) for p in (lane.get('control_points') or [])]
    if len(pts) < 2:
        a = node_by_id[lane['from_node']]['pos']
        b = node_by_id[lane['to_node']]['pos']
        pts = [(a[0], a[2], a[1]), (b[0], b[2], b[1])]
    for a, b in zip(pts, pts[1:]):
        if math.hypot(a[0] - b[0], a[1] - b[1]) >= 0.05:
            lane_segments.append((a[0], a[1], a[2], b[0], b[1], b[2]))


def nearest_lane_y(x, z):
    best = None
    for x0, z0, y0, x1, z1, y1 in lane_segments:
        d, t = seg_dist((x, z), (x0, z0), (x1, z1))
        y = y0 + (y1 - y0) * t
        if best is None or d < best[0]:
            best = (d, y)
    return best


walk_pts = [{'x': s['xyz'][0], 'y': s['xyz'][1], 'z': s['xyz'][2], 'surface': s['surface']}
            for s in WALK['stations']]
walk_samples, distance, nxt = [], 0.0, 0.0
for a, b in zip(walk_pts, walk_pts[1:]):
    L = math.hypot(b['x'] - a['x'], b['z'] - a['z'])
    if L < 1e-9:
        continue
    while nxt <= distance + L + 1e-9:
        t = max(0.0, min(1.0, (nxt - distance) / L))
        walk_samples.append({'x': a['x'] + (b['x'] - a['x']) * t,
                             'y': a['y'] + (b['y'] - a['y']) * t,
                             'z': a['z'] + (b['z'] - a['z']) * t,
                             'surface': b['surface']})
        nxt += 2.0
    distance += L
road_samples = wrong_total = wrong_in = wrong_out = 0
for s in walk_samples:
    if s['surface'] not in ('asphalt', 'deck', 'deck_ramp', 'service_asphalt', 'terrace_asphalt'):
        continue
    n = nearest_lane_y(s['x'], s['z'])
    if n is None:
        continue
    road_samples += 1
    if abs(n[1] - s['y']) > 1.0:
        wrong_total += 1
        if inside(s['x'], s['z'], DJ['footprint']['bounds']):
            wrong_in += 1
        else:
            wrong_out += 1
wl = V['walk_audit']['wrong_level']
check('legacy wrong-level samples recompute to 113', wrong_total == 113 and wl['before_samples'] == 113,
      '%d' % wrong_total)
check('wrong-level split inside/outside the footprint recomputes',
      wrong_in == wl['before_in_footprint'] and wrong_out == wl['before_outside_footprint'],
      '%d / %d' % (wrong_in, wrong_out))
check('road samples in the legacy walk recorded', wl['road_samples'] == road_samples,
      '%d vs %d' % (wl['road_samples'], road_samples))

deck_after = 0
for path in V['walk_paths']:
    for leg in path['legs']:
        check('walk leg names a deck and surface %s/%d' % (path['id'], leg['index']),
              leg['deck'] in ('ground', 'arcade', 'upper') and bool(leg['surface_id']))
        if abs(leg['y_from_m'] - leg['y_to_m']) > 1e-9:
            lc = leg.get('level_change')
            check('walk level change is a stair or ramp %s/%d' % (path['id'], leg['index']),
                  lc is not None and lc['mode'] in ('stair', 'ramp')
                  and lc['edge_id'] in EDGES and EDGES[lc['edge_id']]['mode'] == lc['mode'])
        else:
            check('same-deck walk leg has no level change %s/%d' % (path['id'], leg['index']),
                  leg.get('level_change') is None)
            if leg['surface_id'] in SURF_BY_ID:
                sw = SURF_BY_ID[leg['surface_id']]
                check('walk leg surface level matches its deck %s/%d' % (path['id'], leg['index']),
                      abs(sw['level_y_m'] - leg['y_from_m']) <= 0.01, str(sw['level_y_m']))
            else:
                eid = leg['surface_id'].replace('hk026:surface:', 'hk026:edge:')
                if eid in EDGES:
                    e = EDGES[eid]
                    check('walk leg edge level matches its deck %s/%d' % (path['id'], leg['index']),
                          abs(e['controls_x_y_z_m'][0][1] - leg['y_from_m']) <= 1.0)
        if leg.get('level_change') is None and \
                leg['deck'] != ('ground' if leg['y_from_m'] < 0.5 else 'arcade' if leg['y_from_m'] < 10 else 'upper'):
            deck_after += 1
check('deck-aware wrong-level samples are zero',
      deck_after == 0 and wl['after_samples'] == 0, '%d' % deck_after)

# X1 freeze proof: every frozen record hash and the three supports.
fz = V['x1_freeze']
FROZEN_GEOMETRY = {
    'hk026:crossing:X1': '24666a9d437073dbecc2c950447cc0565ef8d90e87e4fb512369c07415db8d7c',
    'hk026:edge:x1_freight': '385d78d153aed4ab959df8281dc06f861b3fbe1d725cde841f2fc50f3062a100',
    'hk026:edge:P1': '73b63859c01497e9e1cb315016993fb62155608aa60ccbe6e5a16746cab03146',
    'hk026:edge:U1': 'd66db26229cceb58856f95517ab81dccec3bb39a4d3719ccf521737eefba7c0a',
    'hk026:edge:p1_stair_west': 'a66789af77eb09730c1559af2c05293d4b5c107da90ced0b8d798a954b2009c0',
    'hk026:edge:p1_stair_east': '7b9a4738dd608642f14c51584feb9d11325adeb05afb878b5229f1cba2bcbe55',
    'hk026:edge:u1_ramp_west': 'fcca3a4623ca3eb741805dc6188107f74587942448c5c033facd8c6234d3f827',
    'hk026:edge:u1_ramp_east': 'cd4ec6bc5b7be0da664d3babd978ecbaabc999e58948a22d91061e966c868921',
}
stored_geometry = {'hk026:crossing:X1': fz['crossing_sha256']}
stored_geometry.update({s['edge_id']: s['sha256'] for s in fz['supports']})
stored_geometry.update({s['edge_id']: s['sha256'] for s in fz['level_edges']})
check('X1 geometry digests are unchanged across the W0 re-pin',
      stored_geometry == FROZEN_GEOMETRY, '8 of 8 frozen records')
x1_rec = next(c for c in S['crossings'] if c['id'] == 'hk026:crossing:X1')
check('X1 freeze proof hashes the frozen crossing', fz['crossing_sha256'] == canon_sha(x1_rec))
check('X1 freeze proof hashes the whole frozen spines file', fz['spines_sha256'] == file_sha(os.path.join(PLAN, 'spines.json')))
for srow in fz['supports']:
    e = EDGES[srow['edge_id']]
    check('X1 support is unchanged ' + srow['edge_id'].split(':')[-1],
          srow['sha256'] == canon_sha(e) and srow['width_m'] == e['width_m']
          and srow['traversal_mask'] == e['traversal_mask']
          and abs(srow['top_y_m'] - e['controls_x_y_z_m'][0][1]) <= 1e-9)
check('X1 supports are the three distinct levels',
      {s['edge_id']: s['top_y_m'] for s in fz['supports']} ==
      {'hk026:edge:x1_freight': 0.1, 'hk026:edge:P1': 7.1, 'hk026:edge:U1': 14.1})
for lrow in fz['level_edges']:
    e = EDGES[lrow['edge_id']]
    check('X1 level edge is unchanged ' + lrow['edge_id'].split(':')[-1],
          lrow['sha256'] == canon_sha(e) and lrow['mode'] == e['mode']
          and lrow['traversal_mask'] == e['traversal_mask'])
check('X1 has exactly the four frozen level edges',
      {s['edge_id'] for s in fz['level_edges']} ==
      {'hk026:edge:p1_stair_west', 'hk026:edge:p1_stair_east',
       'hk026:edge:u1_ramp_west', 'hk026:edge:u1_ramp_east'})
lv = {l['support_id']: l for l in DJ['x1']['levels']}
check('X1 clearances still recompute',
      abs((lv['hk026:edge:P1']['top_y_m'] - lv['hk026:edge:P1']['thickness_m']) - lv['hk026:edge:x1_freight']['top_y_m'] - 6.35) <= 1e-9
      and abs((lv['hk026:edge:U1']['top_y_m'] - lv['hk026:edge:U1']['thickness_m']) - lv['hk026:edge:P1']['top_y_m'] - 5.80) <= 1e-9
      and abs((lv['hk026:edge:U1']['top_y_m'] - lv['hk026:edge:U1']['thickness_m']) - lv['hk026:edge:x1_freight']['top_y_m'] - 12.80) <= 1e-9)

mv = DJ.get('metrics_v027', {})
check('v027 frontage metrics match the audit',
      mv['served_frontage_m']['after'] == fa['after_served_m']
      and mv['blank_runs']['after'] == 0 and mv['walk_fallback_pct']['before'] == 48.49
      and mv['walk_fallback_pct']['after'] == 0.0
      and mv['wrong_level_samples']['before'] == 113 and mv['wrong_level_samples']['after'] == 0)
check('v027 silhouette metric keeps 5 -> 10',
      mv['distinct_silhouettes'] == {'before': 5, 'after': 10})
check('all 8 chunks audited and 27 same-level sockets declared',
      mv['chunks_audited']['after'] == 8 and mv['door_sockets']['after'] == 27
      and mv['door_sockets']['same_level'] == 27)

print('')
print('%s: %d checks, %d failed' % (DISTRICT, COUNT[0], len(FAILS)))
if FAILS:
    print('failed: ' + ', '.join(FAILS))
sys.exit(1 if FAILS else 0)
