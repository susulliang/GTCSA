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
SURF = json.load(open(os.path.join(PLAN, 'surfaces', 'surfaces.json')))
SURF_INDEX = json.load(open(os.path.join(PLAN, 'surfaces', 'index.json')))
LEDGER = {row['id']: row for row in SURF['surfaces']}
OWNERS = {row['id']: row for row in SURF_INDEX['owners']}
THRESHOLDS = {row['id']: row for row in SURF['thresholds']}
LIVE_STREETS = [row for row in SURF['surfaces']
                if row['id'].startswith('hk026:surface:sheung_wan')
                and row['kind'] in ('sidewalk', 'carriageway')
                and row['level'] == 'ground'
                and ':seam:' not in row['id']]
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


def edges_of(poly):
    return list(zip(poly, poly[1:] + poly[:1]))


def seg_seg_dist(a, b, c, d):
    def orient(p, q, r):
        return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])

    if orient(a, b, c) * orient(a, b, d) < 0 and orient(c, d, a) * orient(c, d, b) < 0:
        return 0.0
    return min(seg_dist(a, c, d)[0], seg_dist(b, c, d)[0],
               seg_dist(c, a, b)[0], seg_dist(d, a, b)[0])


def overlap_len(a, b, c, d, tol=0.08):
    dx, dz = b[0] - a[0], b[1] - a[1]
    length = math.hypot(dx, dz)
    if length == 0:
        return 0.0
    ux, uz = dx / length, dz / length

    def proj(p):
        return (p[0] - a[0]) * ux + (p[1] - a[1]) * uz

    def perp(p):
        return abs(-(p[0] - a[0]) * uz + (p[1] - a[1]) * ux)

    if perp(c) > tol or perp(d) > tol:
        return 0.0
    lo = max(0.0, min(proj(c), proj(d)))
    hi = min(length, max(proj(c), proj(d)))
    return max(0.0, hi - lo)


def point_poly_dist(point, poly):
    if point_in(point, poly):
        return 0.0
    return min(seg_dist(point, a, b)[0] for a, b in edges_of(poly))


def shared_edge(poly_a, poly_b):
    best = (0.0, None, None)
    for i, (a, b) in enumerate(edges_of(poly_a)):
        for j, (c, d) in enumerate(edges_of(poly_b)):
            length = overlap_len(a, b, c, d)
            if length > best[0]:
                best = (length, i, j)
    return best


def point_boundary_dist(point, poly):
    return min(seg_dist(point, a, b)[0] for a, b in edges_of(poly))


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

# ------------------------------------------------ F2 port signature copy (== ports.json)
SIGN_FIELDS = ('status', 'signed_by', 'signed_at')
GEOM_FIELDS = ('pos', 'tangent', 'yaw_deg', 'grade_pct', 'clear_width_m')
touching = [pid for pid, row in PORTS.items()
            if row['owner_district'] == name or name in row['affected_districts']]
check('every filed port copy is a signed bound port',
      all(p['id'] in touching and p.get('status') == 'signed' for p in DJ['ports']),
      '%d filed of %d touching' % (len(DJ['ports']), len(touching)))
for pr in DJ['ports']:
    live = PORTS.get(pr['id'])
    tag = pr['id'].split(':')[-1]
    check('port signature copy status/signed_by/signed_at ' + tag,
          live is not None and all(pr.get(k) == live.get(k) for k in SIGN_FIELDS),
          '%s vs %s' % ({k: pr.get(k) for k in SIGN_FIELDS},
                        {k: live.get(k) for k in SIGN_FIELDS} if live else None))
    for field in GEOM_FIELDS:
        check('port geometry copy %s %s' % (field, tag),
              live is not None and pr.get(field) == live.get(field),
              '%r vs %r' % (pr.get(field), live.get(field) if live else None))

# ------------------------------------------------ detailing contract
DETAIL = DJ.get('detail', {})
KIT = DETAIL.get('kit', {})
RECIPES = set(KIT.get('recipes', []))
CONDS = set(KIT.get('frontage_conditions', []))
rows = DETAIL.get('chunks', [])
frozen_chunks = [tuple(c['coord']) for c in S['chunks'] if c['district'] == name]
check('detail covers all 8 owned chunks', len(rows) == len(frozen_chunks) == 8,
      '%d rows vs %d chunks' % (len(rows), len(frozen_chunks)))
check('detail chunk coordinates match the frozen grid',
      sorted(tuple(r['coord']) for r in rows) == sorted(frozen_chunks))
for r in rows:
    tag = '%d,%d' % tuple(r['coord'])
    check('chunk %s selects a frozen recipe' % tag, r.get('recipe_id') in RECIPES, str(r.get('recipe_id')))
    check('chunk %s frontage condition valid' % tag, r.get('frontage_condition') in CONDS,
          str(r.get('frontage_condition')))
    check('chunk %s names at least one parcel' % tag, bool(r.get('parcels')), str(r.get('parcels')))
    if r.get('disposition') == 'retained':
        keep = r.get('retained_frontage') or {}
        check('retained chunk %s adds no massing' % tag,
              keep.get('new_massing') is False and keep.get('recipe_id') in RECIPES)

for p in parcels:
    tag = p['id'].split(':')[-1]
    check('parcel %s recipe assigned' % tag, p.get('recipe_id') in RECIPES, str(p.get('recipe_id')))
    check('parcel %s frontage condition assigned' % tag, p.get('frontage_condition') in CONDS,
          str(p.get('frontage_condition')))
    check('parcel %s entrance sockets recorded' % tag,
          len(p.get('entrances') or []) >= 1
          or len((p.get('frontage') or {}).get('sockets') or []) >= 1,
          '%d legacy / %d frontage' % (len(p.get('entrances') or []),
                                       len((p.get('frontage') or {}).get('sockets') or [])))
    check('parcel %s grade recorded' % tag,
          isinstance(p.get('grade'), dict) and 'datum_y_m' in p['grade'] and 'levels_m' in p['grade'])
    check('parcel %s reserved voids recorded' % tag, len(p.get('reserved_voids') or []) >= 1,
          '%d' % len(p.get('reserved_voids') or []))
    for v in p.get('reserved_voids') or []:
        if v['kind'] == 'market_aisle':
            check('parcel %s keeps the %s width' % (tag, v['id'].split(':')[-1]),
                  v['clear_width_m'] >= LIM['min_clear_width_m']['walk'], '%.2f' % v['clear_width_m'])
        if v['kind'] == 'delivery_alley':
            check('parcel %s keeps vehicle alley clearance' % tag,
                  v['clear_width_m'] >= LIM['min_clear_width_m']['road']
                  and v['clear_height_m'] >= LIM['min_vehicle_clearance_m'],
                  '%.2f x %.2f' % (v['clear_width_m'], v['clear_height_m']))

gal = DETAIL.get('gallery', {})
check('gallery deck and two stairs recorded',
      bool(gal.get('deck_polygon_xz')) and len(gal.get('stairs') or []) == 2)
for st in gal.get('stairs') or []:
    check('gallery stair grade within limit ' + st['id'].split(':')[-1],
          abs(st['grade_pct']) <= LIM['max_grade_pct']['stair'], '%.2f' % st['grade_pct'])
    check('gallery stair width within limit ' + st['id'].split(':')[-1],
          st['width_m'] >= LIM['min_clear_width_m']['stair'], '%.2f' % st['width_m'])
check('gallery soffit keeps pedestrian clearance',
      gal.get('soffit_y_m', 0) >= LIM['min_pedestrian_clearance_m'],
      '%.2f' % gal.get('soffit_y_m', 0))
aisle = DETAIL.get('aisle', {})
lay = aisle.get('layers', [])
check('three overhead layers recorded in the aisle', len(lay) == 3, '%d' % len(lay))
check('overhead layers are ordered below the gallery',
      [l['order'] for l in lay] == [1, 2, 3] and lay[-1]['soffit_y_m'] < gal.get('deck_y_m', 0),
      str([(l['kind'], l.get('soffit_y_m', l.get('y_m'))) for l in lay]))
check('aisle keeps the frozen minimum width', aisle.get('clear_width_m', 0) >= LIM['min_clear_width_m']['walk'])
check('market landmark ends the aisle sightline',
      aisle.get('landmark', {}).get('height_m', 0) >= 6.0
      and aisle['landmark']['pos'][2] == aisle['centerline_xz'][0][1])
check('gallery supports stand outside the 6 m aisle',
      all(abs(s['pos'][0] - aisle['centerline_xz'][0][0]) >= aisle['clear_width_m'] / 2.0
          for s in gal.get('supports', [])))


rt = DJ['route']
check('route reaches the gallery level', max(rt['levels_m']) == 6.0, str(max(rt['levels_m'])))
check('route starts and ends at street level',
      rt['levels_m'][0] == 0.1 and rt['levels_m'][-1] == 0.1)
check('route uses two stair legs', sorted(l['index'] for l in rt['legs'] if l['traversal'] == 'stair') == [6, 9],
      str([(l['index'], l['traversal']) for l in rt['legs']]))
check('gallery stations sit on the deck',
      all(abs(rt['levels_m'][i] - 6.0) < 1e-9 for i in (6, 7, 8)))

# ------------------------------------------------ v0.2.7 W2 frontage contract
MAX_BUILD_TO = (DJ.get('frontage_contract') or {}).get('max_build_to_m', 12.0)
ALL_RECIPES = set(RECIPES) | {'mid_rise_infill'}
FRONTAGE_ROWS = {}
for p in parcels:
    tag = p['id'].split(':')[-1]
    poly = [tuple(q) for q in p['polygon_xz']]
    f = p.get('frontage')
    check('frontage record ' + tag,
          isinstance(f, dict) and f.get('contract') == 'v027.frontage.v1')
    check('parcel recipe in the frozen families or MidRiseInfill ' + tag,
          p.get('recipe_id') in ALL_RECIPES, str(p.get('recipe_id')))
    if not isinstance(f, dict):
        continue
    FRONTAGE_ROWS[tag] = f
    edge = f.get('edge')
    check('frontage edge index ' + tag, isinstance(edge, int) and 0 <= edge < len(poly),
          str(edge))
    if not isinstance(edge, int) or not (0 <= edge < len(poly)):
        continue
    a, b = poly[edge], poly[(edge + 1) % len(poly)]
    edge_len = math.hypot(b[0] - a[0], b[1] - a[1])
    shared = [other['id'].split(':')[-1] for other in parcels
              if other['id'] != p['id']
              and any(overlap_len(a, b, c, d) >= 1.0
                      for c, d in edges_of([tuple(q) for q in other['polygon_xz']]))]
    check('frontage edge is not a party wall ' + tag, not shared, ', '.join(shared))

    surface = LEDGER.get(f.get('surface', {}).get('id'))
    check('frontage surface exists in the ledger ' + tag, surface is not None,
          str(f.get('surface', {}).get('id')))
    if surface is not None:
        check('frontage surface is a street kind ' + tag,
              surface['kind'] in ('sidewalk', 'carriageway'), surface['kind'])
        check('frontage surface is owned by a street owner ' + tag,
              OWNERS.get(surface['owner_id'], {}).get('role') == 'street',
              str(surface['owner_id']))
        check('frontage surface level is the parcel support level ' + tag,
              surface['level'] == 'ground' and abs(surface['level_y_m'] - 0.1) < 1e-9,
              '%s %.3f' % (surface['level'], surface['level_y_m']))
        half = edge_len / 2.0
        s0 = f['run_interval_m'][0] + half
        s1 = f['run_interval_m'][1] + half
        check('frontage run matches its interval ' + tag,
              abs((s1 - s0) - f['run_m']) <= 0.02,
              '%.3f vs %.3f' % (s1 - s0, f['run_m']))
        samples = max(2, int(edge_len / 0.25) + 1)
        dists = []
        for step in range(samples):
            station = edge_len * step / (samples - 1)
            if s0 - 0.05 <= station <= s1 + 0.05:
                point = (a[0] + (b[0] - a[0]) * station / edge_len,
                         a[1] + (b[1] - a[1]) * station / edge_len)
                dists.append(point_poly_dist(point, surface['polygon_xz']))
        check('every frontage run sample is inside the build-to tolerance ' + tag,
              bool(dists) and max(dists) <= MAX_BUILD_TO + 0.01,
              'max %.2f <= %.2f' % (max(dists), MAX_BUILD_TO))
        check('build-to recomputes from the run ' + tag,
              bool(dists) and abs(min(dists) - f['build_to_m']) <= 0.02,
              '%.3f vs %.3f' % (min(dists), f['build_to_m']))
        check('build-to does not exceed the declared maximum ' + tag,
              f['build_to_m'] <= MAX_BUILD_TO + 1e-6, '%.3f' % f['build_to_m'])

    support = f.get('support', {})
    check('support level recorded ' + tag,
          support.get('kind') == 'sidewalk_slab'
          and support.get('level') == 'ground'
          and abs(support.get('y_m', -1) - 0.1) < 1e-9,
          '%s %s %.2f' % (support.get('kind'), support.get('level'), support.get('y_m', -1)))

    sidewalk = LEDGER.get(f.get('sidewalk', {}).get('id'))
    check('frontage sidewalk exists in the ledger ' + tag, sidewalk is not None,
          str(f.get('sidewalk', {}).get('id')))
    if sidewalk is not None:
        check('frontage sidewalk is same-level ' + tag,
              sidewalk['kind'] == 'sidewalk' and sidewalk['level'] == 'ground'
              and abs(sidewalk['level_y_m'] - 0.1) < 1e-9,
              '%s %s %.3f' % (sidewalk['kind'], sidewalk['level'], sidewalk['level_y_m']))

    sockets = f.get('sockets') or []
    check('frontage has at least one door socket ' + tag, bool(sockets), '%d' % len(sockets))
    stations = []
    for socket in sockets:
        x, y, z = socket['pos']
        check('socket stays on the frontage edge ' + tag,
              socket.get('edge') == edge
              and seg_dist((x, z), a, b)[0] <= 0.05,
              '%.3f m off edge' % seg_dist((x, z), a, b)[0])
        check('socket is at the support level ' + tag,
              abs(y - 0.1) < 1e-9 and socket.get('level') == 'ground',
              '%.3f %s' % (y, socket.get('level')))
        check('socket width is a shop or service bay ' + tag,
              2.0 - 1e-9 <= socket.get('width_m', 0) <= 2.4 + 1e-9,
              '%.2f' % socket.get('width_m', 0))
        row = LEDGER.get(socket.get('sidewalk_surface_id'))
        check('socket names a real same-level sidewalk ' + tag,
              row is not None and row['kind'] == 'sidewalk'
              and row['level'] == 'ground' and abs(row['level_y_m'] - 0.1) < 1e-9,
              str(socket.get('sidewalk_surface_id')))
        if row is not None:
            approach = point_poly_dist((x, z), row['polygon_xz'])
            check('socket approach recomputes ' + tag,
                  abs(approach - socket.get('approach_m', -1)) <= 0.02,
                  '%.3f vs %.3f' % (approach, socket.get('approach_m', -1)))
            check('socket approach is inside the build-to tolerance ' + tag,
                  approach <= MAX_BUILD_TO + 0.01, '%.2f' % approach)
        threshold = THRESHOLDS.get(socket.get('threshold_surface_id'))
        if socket.get('threshold_surface_id'):
            check('socket threshold exists and joins the same sidewalk ' + tag,
                  threshold is not None
                  and threshold.get('joins_sidewalk') == socket['sidewalk_surface_id'],
                  str(socket.get('threshold_surface_id')))
            if threshold is not None:
                threshold_surface = LEDGER.get(threshold['surface_id'])
                check('socket threshold is same-level ' + tag,
                      threshold_surface is not None
                      and threshold_surface['level'] == 'ground'
                      and abs(threshold_surface['level_y_m'] - 0.1) < 1e-9)
                if threshold_surface is not None:
                    check('socket threshold touches the frontage edge ' + tag,
                          min(seg_seg_dist(a, b, c, d)
                              for c, d in edges_of(threshold_surface['polygon_xz'])) <= 0.36,
                          'threshold is not adjacent to the wall')
        stations.append(x * (b[0] - a[0]) / edge_len + z * (b[1] - a[1]) / edge_len)

    # door cadence: no unexplained blank run over 15 m
    if sockets:
        lo = f['run_interval_m'][0] + edge_len / 2.0
        hi = f['run_interval_m'][1] + edge_len / 2.0
        ordered = sorted((s['along_m'] + edge_len / 2.0, s['width_m']) for s in sockets)
        gaps = [max(0.0, ordered[0][0] - lo - ordered[0][1] / 2.0)]
        for left, right in zip(ordered, ordered[1:]):
            gaps.append(max(0.0, right[0] - left[0] - left[1] / 2.0 - right[1] / 2.0))
        gaps.append(max(0.0, hi - ordered[-1][0] - ordered[-1][1] / 2.0))
        check('frontage door cadence leaves no >15 m blank run ' + tag,
              max(gaps) <= 15.0 + 1e-6, '%.2f m' % max(gaps))
    check('interior fill area recomputes ' + tag,
          abs(f.get('interior_m2', -1) - max(0.0, area(poly) - 6.0 * f['run_m'])) <= 0.5,
          '%.1f' % f.get('interior_m2', -1))

# Party walls: reciprocal, measured and limited to touching pairs.
party_pairs = 0
party_length = 0.0
for i in range(len(parcels)):
    for j in range(i + 1, len(parcels)):
        left, right = parcels[i], parcels[j]
        length, left_edge, right_edge = shared_edge(
            [tuple(q) for q in left['polygon_xz']],
            [tuple(q) for q in right['polygon_xz']])
        left_rows = [w for w in (left.get('frontage') or {}).get('party_walls', [])
                     if w.get('neighbour') == right['id']]
        right_rows = [w for w in (right.get('frontage') or {}).get('party_walls', [])
                      if w.get('neighbour') == left['id']]
        if length >= 1.0:
            party_pairs += 1
            party_length += length
            check('party wall pair %s/%s is declared both ways'
                  % (left['id'].split(':')[-1], right['id'].split(':')[-1]),
                  len(left_rows) == 1 and len(right_rows) == 1,
                  '%d / %d' % (len(left_rows), len(right_rows)))
            if left_rows and right_rows:
                check('party wall pair %s/%s matches the shared edges and length'
                      % (left['id'].split(':')[-1], right['id'].split(':')[-1]),
                      left_rows[0].get('edge') == left_edge
                      and right_rows[0].get('edge') == right_edge
                      and abs(left_rows[0].get('length_m', 0) - length) <= 0.05
                      and abs(right_rows[0].get('length_m', 0) - length) <= 0.05,
                      '%s/%s %.2f' % (left_rows[0].get('edge'), right_rows[0].get('edge'), length))
        else:
            check('non-touching pair %s/%s has no party wall'
                  % (left['id'].split(':')[-1], right['id'].split(':')[-1]),
                  not left_rows and not right_rows)

# Interior-fill register.
fill = DJ.get('interior_fill') or []
check('interior fill registered', len(fill) == 1, '%d rows' % len(fill))
if fill:
    row = fill[0]
    infill = next((p for p in parcels if p['id'] == row.get('parcel_id')), None)
    check('interior fill parcel exists', infill is not None, str(row.get('parcel_id')))
    check('interior fill uses MidRiseInfill', row.get('recipe_id') == 'mid_rise_infill',
          str(row.get('recipe_id')))
    if row.get('polygon_xz'):
        check('interior fill area recomputes',
              abs(row.get('area_m2', -1) - area([tuple(q) for q in row['polygon_xz']])) <= 0.5)
        if infill:
            check('interior fill wing lies inside its parcel',
                  all(point_in(tuple(q), [tuple(v) for v in infill['polygon_xz']])
                      or point_poly_dist(tuple(q), [tuple(v) for v in infill['polygon_xz']]) <= 0.01
                      for q in row['polygon_xz']))
    check('interior fill declares its party wall',
          row.get('party_walls') == 1
          and len((infill or {}).get('frontage', {}).get('party_walls', [])) == 1,
          str(row.get('party_walls')))

# Legacy W3 entrances: real surface or explicitly internal, and honest setback.
for p in parcels:
    tag = p['id'].split(':')[-1]
    for entrance in p.get('entrances') or []:
        status = entrance.get('surface_status')
        check('legacy entrance %s has a surface status %s'
              % (entrance['id'].split(':')[-1], tag),
              status in ('street', 'set_back', 'internal'), str(status))
        if status in ('street', 'set_back'):
            row = LEDGER.get(entrance.get('surface_id'))
            check('legacy entrance %s %s names a real street surface'
                  % (entrance['id'].split(':')[-1], tag), row is not None,
                  str(entrance.get('surface_id')))
            if row is not None:
                dist = point_boundary_dist((entrance['pos'][0], entrance['pos'][2]),
                                           row['polygon_xz'])
                check('legacy entrance %s %s setback recomputes'
                      % (entrance['id'].split(':')[-1], tag),
                      abs(dist - entrance.get('surface_distance_m', -1)) <= 0.05,
                      '%.2f vs %.2f' % (dist, entrance.get('surface_distance_m', -1)))
                check('legacy entrance %s %s status matches its setback'
                      % (entrance['id'].split(':')[-1], tag),
                      (status == 'street') == (dist <= MAX_BUILD_TO + 1e-6),
                      '%.2f' % dist)
        else:
            check('legacy internal entrance %s %s is not a street door'
                  % (entrance['id'].split(':')[-1], tag),
                  entrance.get('surface_kind') == 'internal')

# Recomputed district frontage metrics.
runs = [f['run_m'] for f in FRONTAGE_ROWS.values()]
eligible = sum(runs)
served = sum(f['run_m'] for f in FRONTAGE_ROWS.values() if f.get('sockets'))
fallback = sum(f['run_m'] for f in FRONTAGE_ROWS.values()
               if f.get('surface', {}).get('id') not in LEDGER
               or OWNERS.get(f.get('surface', {}).get('owner_id', ''), {}).get('role') != 'street')
doors = sum(len(f.get('sockets') or []) for f in FRONTAGE_ROWS.values())
blanks = []
for tag, f in FRONTAGE_ROWS.items():
    p = next(row for row in parcels if row['id'].split(':')[-1] == tag)
    poly = [tuple(q) for q in p['polygon_xz']]
    a, b = poly[f['edge']], poly[(f['edge'] + 1) % len(poly)]
    edge_len = math.hypot(b[0] - a[0], b[1] - a[1])
    lo = f['run_interval_m'][0] + edge_len / 2.0
    hi = f['run_interval_m'][1] + edge_len / 2.0
    ordered = sorted((s['along_m'] + edge_len / 2.0, s['width_m']) for s in f['sockets'])
    gaps = [max(0.0, ordered[0][0] - lo - ordered[0][1] / 2.0)]
    for left, right in zip(ordered, ordered[1:]):
        gaps.append(max(0.0, right[0] - left[0] - left[1] / 2.0 - right[1] / 2.0))
    gaps.append(max(0.0, hi - ordered[-1][0] - ordered[-1][1] / 2.0))
    blanks.append(max(gaps))

m = DJ['metrics']
check('eligible frontage recomputes', abs(m['eligible_frontage_m']['value'] - eligible) <= 0.02,
      '%.2f' % eligible)
check('served frontage recomputes', abs(m['served_frontage_m']['value'] - served) <= 0.02,
      '%.2f' % served)
check('served frontage percent recomputes',
      abs(m['served_frontage_pct']['value'] - 100.0 * served / eligible) <= 0.02,
      '%.2f' % (100.0 * served / eligible))
check('blank run longest recomputes',
      abs(m['blank_run_longest_m']['value'] - max(blanks)) <= 0.02,
      '%.2f' % max(blanks))
check('frontage fallback share recomputes',
      abs(m['fallback_share_pct']['value'] - 100.0 * fallback / eligible) <= 0.02,
      '%.2f' % (100.0 * fallback / eligible))
check('frontage door count recomputes', m['frontage_doors']['value'] == doors, '%d' % doors)
check('party wall pair count recomputes', m['party_wall_pairs']['value'] == party_pairs,
      '%d' % party_pairs)
check('party wall length recomputes',
      abs(m['party_wall_length_m']['value'] - party_length) <= 0.05, '%.2f' % party_length)
check('v0.2.6 longest blank after value follows the new cadence',
      abs(m['longest_blank_eligible_frontage_m']['after_proposed'] - max(blanks)) <= 0.02)
check('v0.2.6 served percent after value follows the frontage sockets',
      abs(m['pct_frontage_served_by_doors_or_active_uses']['after_proposed']
          - 100.0 * served / eligible) <= 0.02)

# Before metrics: recompute from the committed Wave 1 baseline.
ROOT = os.path.abspath(os.path.join(PLAN, '..', '..', '..', '..'))
BEFORE_PATH = os.path.join(ROOT, 'captures', 'v027', 'w2-d1-sheung-wan', 'before', 'district.json')
BEFORE = json.load(open(BEFORE_PATH)) if os.path.exists(BEFORE_PATH) else None
if BEFORE:
    before_parcels = BEFORE['parcels']
    street_rows = [row for row in LIVE_STREETS]
    within = 0
    for p in before_parcels:
        poly = [tuple(q) for q in p['polygon_xz']]
        best = min(min(seg_seg_dist(a, b, c, d) for c, d in edges_of(row['polygon_xz']))
                   for a, b in edges_of(poly) for row in street_rows)
        within += 1 if best <= MAX_BUILD_TO else 0
    before_doors = sum(1 for p in before_parcels for e in (p.get('entrances') or [])
                       if e.get('surface_id') in LEDGER)
    before_sil = len({p['silhouette'] for p in before_parcels})
    before_party = 0
    for i in range(len(before_parcels)):
        for j in range(i + 1, len(before_parcels)):
            length, _, _ = shared_edge([tuple(q) for q in before_parcels[i]['polygon_xz']],
                                       [tuple(q) for q in before_parcels[j]['polygon_xz']])
            before_party += 1 if length >= 1.0 else 0
    check('before baseline has no frontage records',
          all('frontage' not in p for p in before_parcels))
    check('before baseline parcels within the 12 m tolerance recompute', within == 8,
          '%d of %d' % (within, len(before_parcels)))
    check('before baseline resolving doors recompute', before_doors == 0, '%d' % before_doors)
    check('before baseline silhouettes recompute', before_sil == 4, '%d' % before_sil)
    check('before baseline party walls recompute', before_party == 0, '%d' % before_party)
    print('[w2-before] parcels=%d frontage_records=%d within_build_to=%d '
          'resolving_doors=%d served_m=0 fallback_pct=100 party_pairs=%d silhouettes=%d'
          % (len(before_parcels), 0, within, before_doors, before_party, before_sil))
print('[w2-after] parcels=%d frontage_runs=%d eligible_m=%.2f served_m=%.2f '
      'served_pct=%.2f blank_m=%.2f fallback_pct=%.2f doors=%d party_pairs=%d '
      'party_m=%.2f max_build_to=%.2f'
      % (len(parcels), len(FRONTAGE_ROWS), eligible, served, 100.0 * served / eligible,
         max(blanks), 100.0 * fallback / eligible, doors, party_pairs, party_length,
         max(f['build_to_m'] for f in FRONTAGE_ROWS.values())))

check('metric scopes are declared', all('method' in v for v in DJ['metrics'].values()))


def _svg_plan(path):
    """CPU structural plan: 8 owned chunks, ledger streets, frontage runs."""
    scale = 1.7
    gap = 26
    margin = 28
    cols = 4
    rows = 2
    panel = 128 * scale
    width = int(margin * 2 + cols * panel + (cols - 1) * gap)
    height = int(margin * 2 + 70 + rows * panel + (rows - 1) * gap)
    out = ['<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="%d" '
           'viewBox="0 0 %d %d">' % (width, height, width, height),
           '<rect width="100%" height="100%" fill="#0d1117"/>',
           '<text x="%d" y="30" fill="#e6edf3" font-family="monospace" font-size="18">'
           'D1 Sheung Wan - v0.2.7 W2 frontage plan (8 owned chunks)</text>' % margin,
           '<text x="%d" y="50" fill="#8b949e" font-family="monospace" font-size="11">'
           'green = frontage run on a real owned ledger street; yellow = door socket; '
           'red = party wall; cyan dash = build-to line</text>' % margin]
    chunks = sorted(DJ['footprint']['chunks'], key=lambda c: (c['coord'][1], c['coord'][0]))
    for number, chunk in enumerate(chunks):
        cx, cz = chunk['coord']
        col = (cz + 2) % cols
        row = (cx + 3) % rows
        px = margin + col * (panel + gap)
        py = margin + 70 + row * (panel + gap)
        clip = 'chunk%d' % number
        x0, z0 = cx * 128, cz * 128
        out.append('<clipPath id="%s"><rect x="%.2f" y="%.2f" width="%.2f" height="%.2f"/></clipPath>'
                   % (clip, px, py, panel, panel))
        out.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="#161b22" '
                   'stroke="#30363d"/>' % (px, py, panel, panel))
        out.append('<g clip-path="url(#%s)">' % clip)

        def xy(point):
            return (px + (point[0] - x0) * scale,
                    py + (z0 + 128 - point[1]) * scale)

        for row_ in LIVE_STREETS:
            if not any(x0 - 1 <= p[0] <= x0 + 129 and z0 - 1 <= p[1] <= z0 + 129
                       for p in row_['polygon_xz']):
                continue
            color = '#8b949e' if row_['kind'] == 'sidewalk' else '#2d333b'
            points = ' '.join('%.2f,%.2f' % xy(p) for p in row_['polygon_xz'])
            out.append('<polygon points="%s" fill="%s" fill-opacity="0.55" stroke="%s" '
                       'stroke-width="0.4"/>' % (points, color, color))
        for parcel in parcels:
            points = ' '.join('%.2f,%.2f' % xy(p) for p in parcel['polygon_xz'])
            out.append('<polygon points="%s" fill="#1f6feb" fill-opacity="0.16" '
                       'stroke="#58a6ff" stroke-width="0.8"/>' % points)
            f = parcel['frontage']
            poly = [tuple(q) for q in parcel['polygon_xz']]
            a, b = poly[f['edge']], poly[(f['edge'] + 1) % len(poly)]
            half = math.hypot(b[0] - a[0], b[1] - a[1]) / 2.0
            p0 = (a[0] + (b[0] - a[0]) * (half + f['run_interval_m'][0]) / (2 * half),
                  a[1] + (b[1] - a[1]) * (half + f['run_interval_m'][0]) / (2 * half))
            p1 = (a[0] + (b[0] - a[0]) * (half + f['run_interval_m'][1]) / (2 * half),
                  a[1] + (b[1] - a[1]) * (half + f['run_interval_m'][1]) / (2 * half))
            out.append('<line x1="%.2f" y1="%.2f" x2="%.2f" y2="%.2f" stroke="#3fb950" '
                       'stroke-width="4" stroke-linecap="round"/>' % (xy(p0) + xy(p1)))
            for socket in f['sockets']:
                sx, sy = xy((socket['pos'][0], socket['pos'][2]))
                out.append('<circle cx="%.2f" cy="%.2f" r="2.2" fill="#f2cc60"/>'
                           % (sx, sy))
            mid = ((p0[0] + p1[0]) / 2.0, (p0[1] + p1[1]) / 2.0)
            surface = LEDGER[f['surface']['id']]
            nearest = min((p for edge in edges_of(surface['polygon_xz']) for p in edge),
                          key=lambda q: math.hypot(q[0] - mid[0], q[1] - mid[1]))
            out.append('<line x1="%.2f" y1="%.2f" x2="%.2f" y2="%.2f" stroke="#39c5cf" '
                       'stroke-width="0.9" stroke-dasharray="3,3"/>' % (xy(mid) + xy(nearest)))
            for wall in f['party_walls']:
                wi = wall['edge']
                wa, wb = poly[wi], poly[(wi + 1) % len(poly)]
                out.append('<line x1="%.2f" y1="%.2f" x2="%.2f" y2="%.2f" stroke="#f85149" '
                           'stroke-width="3"/>' % (xy(wa) + xy(wb)))
            centroid = (sum(q[0] for q in poly) / len(poly),
                        sum(q[1] for q in poly) / len(poly))
            lx, ly = xy(centroid)
            out.append('<text x="%.2f" y="%.2f" fill="#e6edf3" font-family="monospace" '
                       'font-size="7">%s</text>' % (lx, ly,
                                                   parcel['id'].split(':')[-1].replace('_', ' ')))
        out.append('</g>')
        out.append('<text x="%.2f" y="%.2f" fill="#8b949e" font-family="monospace" '
                   'font-size="10">chunk %d,%d</text>' % (px, py - 6, cx, cz))
    out.append('</svg>')
    open(path, 'w').write('\n'.join(out) + '\n')


def _svg_section(path):
    """CPU structural sections: support 0.10, wall at build-to, door void."""
    row_h = 66
    width = 1120
    height = 90 + row_h * len(parcels)
    scale = 44.0
    x0 = 250
    out = ['<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="%d" '
           'viewBox="0 0 %d %d">' % (width, height, width, height),
           '<rect width="100%" height="100%" fill="#0d1117"/>',
           '<text x="24" y="30" fill="#e6edf3" font-family="monospace" font-size="18">'
           'D1 Sheung Wan - frontage sections (support 0.10 m, build-to line, door void)</text>',
           '<text x="24" y="50" fill="#8b949e" font-family="monospace" font-size="11">'
           'grey = sidewalk slab; blue = building wall; yellow = 2.0-2.4 m door void; '
           'dash = 6.0 m gallery / upper floor</text>']
    for number, parcel in enumerate(parcels):
        f = parcel['frontage']
        base = 78 + number * row_h + 40
        out.append('<text x="24" y="%d" fill="#e6edf3" font-family="monospace" '
                   'font-size="9">%s</text>' % (base - 34, parcel['id'].split(':')[-1]))
        out.append('<text x="24" y="%d" fill="#8b949e" font-family="monospace" '
                   'font-size="8">run %.1f m / %d sockets / bt %.2f m</text>'
                   % (base - 24, f['run_m'], len(f['sockets']), f['build_to_m']))
        out.append('<line x1="%d" y1="%d" x2="%d" y2="%d" stroke="#30363d" '
                   'stroke-width="0.7"/>' % (x0 - 20, base, x0 + 16 * scale, base))
        bx = x0 + f['build_to_m'] * scale
        out.append('<rect x="%.2f" y="%d" width="%.2f" height="7" fill="#8b949e"/>'
                   % (bx, base, 2.6 * scale))
        out.append('<line x1="%.2f" y1="%d" x2="%.2f" y2="%d" stroke="#58a6ff" '
                   'stroke-width="3"/>' % (bx, base, bx, base - 2.4 * 14))
        out.append('<line x1="%.2f" y1="%d" x2="%.2f" y2="%d" stroke="#58a6ff" '
                   'stroke-width="2"/>' % (bx, base - 6.0 * 7, bx, base - 6.0 * 14))
        out.append('<line x1="%.2f" y1="%d" x2="%.2f" y2="%d" stroke="#58a6ff" '
                   'stroke-width="1" stroke-dasharray="4,3"/>'
                   % (bx, base - 6.0 * 14, bx + 2.2 * scale, base - 6.0 * 14))
        out.append('<circle cx="%.2f" cy="%d" r="2.4" fill="#f2cc60"/>'
                   % (bx, base - 1.2 * 7))
        out.append('<text x="%.2f" y="%d" fill="#39c5cf" font-family="monospace" '
                   'font-size="8">bt %.2f</text>' % (bx + 4, base - 8, f['build_to_m']))
        out.append('<text x="%d" y="%d" fill="#8b949e" font-family="monospace" '
                   'font-size="8">0.10 datum</text>' % (x0 - 18, base + 13))
    out.append('</svg>')
    open(path, 'w').write('\n'.join(out) + '\n')


if '--evidence' in sys.argv:
    target = os.path.join(ROOT, 'captures', 'v027', 'w2-d1-sheung-wan')
    os.makedirs(target, exist_ok=True)
    _svg_plan(os.path.join(target, 'frontage_plan.svg'))
    _svg_section(os.path.join(target, 'frontage_section.svg'))
    print('[w2-evidence] %s/frontage_plan.svg %s/frontage_section.svg' % (target, target))

print('')
print('%s: %d checks, %d failed' % (DISTRICT, COUNT[0], len(FAILS)))
if FAILS:
    print('failed: ' + ', '.join(FAILS))
sys.exit(1 if FAILS else 0)
