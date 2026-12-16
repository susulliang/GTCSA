#!/usr/bin/env python3
"""Contract-gate checks for one hk_downtown district submission (stdlib only).

Recomputes everything from the frozen plan_v026 graph: footprint and chunk count,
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

print('')
print('%s: %d checks, %d failed' % (DISTRICT, COUNT[0], len(FAILS)))
if FAILS:
    print('failed: ' + ', '.join(FAILS))
sys.exit(1 if FAILS else 0)
