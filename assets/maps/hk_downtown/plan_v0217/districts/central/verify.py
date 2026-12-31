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
    # F2: the district copy must equal ports.json revision 2. Coordinates are
    # compared too so a signature cannot be copied over a moved record.
    for field in ('status', 'signed_by', 'signed_at', 'pos', 'tangent',
                  'yaw_deg', 'grade_pct', 'clear_width_m'):
        check('district copy equals ports.json %s %s' % (pid.split(':')[-1], field),
              pr.get(field) == live.get(field),
              '%r vs %r' % (pr.get(field), live.get(field)))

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

# ---------------------------------------------------------------- W3 detail layer
REPO = os.path.abspath(os.path.join(HERE, '..', '..', '..', '..', '..', '..'))
CAP = os.path.join(REPO, 'captures', 'v026', 'central')
DET = DJ.get('detail')
check('detail layer present', isinstance(DET, dict))
if DET:
    rows = DET['chunks']
    allowed = {'crescent_podium', 'stepped_terrace', 'perforated_megablock', 'recessed_service_base'}
    chunk_ids = set(c['id'] for c in chunks)
    check('detail covers all 8 owned chunks',
          len(rows) == len(chunks) and set(r['chunk'] for r in rows) == chunk_ids,
          '%d rows' % len(rows))
    assignments = [a for r in rows for a in r['recipes']]
    check('every recipe id is one of the four frozen W3 ids',
          all(a['recipe_id'] in allowed for a in assignments),
          ', '.join(sorted(set(a['recipe_id'] for a in assignments))))
    check('every frontage condition is arcade or service',
          all(a['frontage_condition'] in ('arcade', 'service') for a in assignments))
    check('every reworked chunk selects at least one recipe',
          all(r['recipes'] for r in rows if r['disposition'] == 'reworked'))
    check('retained hero chunks are dressing-only',
          all(r['detail_mode'] == 'retained_dressing_only' and not r['recipes']
              for r in rows if r['disposition'] == 'retained'))

    dps = {p['id']: p for p in DET['parcels']}
    pids = set(p['id'] for p in parcels)
    check('all six parcels have a detail row', set(dps) == pids, '%d rows' % len(dps))
    cmap = {a['target']: a for a in assignments if a['kind'] == 'parcel'}
    check('parcel detail recipe equals the chunk-row recipe',
          all(p in cmap and dps[p]['recipe_id'] == cmap[p]['recipe_id'] for p in dps if p in cmap))
    check('19 parcel entrances recorded',
          sum(len(p['doors']) for p in dps.values()) == 19,
          '%d doors' % sum(len(p['doors']) for p in dps.values()))

    streets = {s['id']: s for s in DET['streets']}
    cs = streets.get('hk026:proposed_surface:central_commercial_street')
    svc = streets.get('hk026:proposed_surface:central_service_lane')
    check('commercial street keeps 10 m clear', cs is not None and cs['width_m'] == 10.0)
    check('service lane keeps 6 m clear', svc is not None and svc['width_m'] == 6.0)
    check('landmark axis stays at x=-55', cs is not None and cs['axis']['x_m'] == -55.0)

    wet = DET['wet_patches']
    check('wet patches are local and bounded',
          len(wet) == 8 and all(w['size_m'][0] * w['size_m'][1] <= 20.0 for w in wet),
          '%d patches' % len(wet))
    check('wet roughness stays local, not a mirror everywhere',
          all(0.10 <= w['roughness'] <= 0.25 for w in wet))
    check('12 restrained lamps recorded', len(DET['lights']) == 12)
    check('6 service vents recorded', len(DET['service_elements']) == 6)
    check('5 signs, one opposed pair on the commercial street', len(DET['signs']) == 5)
    check('editor override reserved as a void',
          any(v.get('kind') == 'anchor_buffer' and v.get('center_xz') == [69.8, 167.1]
              for v in DET['reserved_voids']))

    ap = DET['anchor_preservation']
    check('anchor ledger claims 100 rows / 12 kinds',
          ap['row_count'] == 100 and ap['kind_count'] == 12 and ap['moved'] == 0)
    apath = os.path.join(CAP, 'anchors_preserved.json')
    check('anchor evidence file exists', os.path.exists(apath), apath)
    if os.path.exists(apath):
        ad = json.load(open(apath))
        ids = [i for v in ad['ids_by_kind'].values() for i in v]
        check('anchor evidence holds 100 unique ids in 12 kinds',
              ad['ledger_row_count'] == 100 and ad['kind_count'] == 12
              and len(ids) == 100 == len(set(ids)))
        src = open(os.path.join(REPO, 'crates/GTCSA/src/main.rs')).read()
        check('every preserved id exists in main.rs#w4_ledger',
              all(('"%s"' % i) in src for i in ids))

    ppath = os.path.join(CAP, 'playable_proof.json')
    check('playable proof file exists', os.path.exists(ppath), ppath)
    if os.path.exists(ppath):
        pp = json.load(open(ppath))
        check('mission, arrest and vehicle entry each have CPU evidence',
              all(r.get('cpu_evidence') and r.get('cpu_evidence') != 'PENDING'
                  for r in pp['runs'].values()))
        check('mission, arrest and vehicle entry each have an environment split',
              all('in_engine' in r for r in pp['runs'].values()))

    ppath = os.path.join(CAP, 'pose_manifest.json')
    check('pose manifest exists', os.path.exists(ppath), ppath)
    if os.path.exists(ppath):
        pm = json.load(open(ppath))
        check('precision set has 8 poses', len(pm['precision_set']) == 8)
        check('every skipped pose names a command or a blocker',
              all(p.get('command') or p.get('status') == 'blocked_no_sign_emission_flag'
                  for p in pm['precision_set']))

    c = DET['cost']
    check('cost under 64 high-batch submissions', c['new_high_batches'] <= 64,
          '%d' % c['new_high_batches'])
    check('HLOD under 1,500 triangles per assignment', c['max_hlod_per_assignment'] <= 1500,
          '%d' % c['max_hlod_per_assignment'])
    check('cost table reports non-zero high triangles', c['total_high_tris'] > 0,
          '%d' % c['total_high_tris'])

    rpath = os.path.join(CAP, 'reference_log.md')
    check('reference log exists', os.path.exists(rpath), rpath)
    if os.path.exists(rpath):
        rl = open(rpath).read()
        check('reference log records both required images and digests',
              'target.tiff' in rl and '6b4477a214466d3e264fa982464fd6be0f2bd2a856dacfb535701a69ab1a3bd6' in rl
              and 'city_plan.png' in rl
              and 'f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57' in rl)

# ---------------------------------------------------------------- v0.2.7 D2 compliance layer
def seg_len(a, b):
    return math.hypot(b[0] - a[0], b[1] - a[1])


def line_dist(p, a, b):
    dx, dz = b[0] - a[0], b[1] - a[1]
    L = math.hypot(dx, dz)
    if L == 0:
        return math.hypot(p[0] - a[0], p[1] - a[1])
    return abs((p[0] - a[0]) * dz - (p[1] - a[1]) * dx) / L


def point_on(p, a, b, tol=0.06):
    return seg_dist(p, a, b)[0] <= tol


def rect_of_poly(poly):
    xs = [q[0] for q in poly]; zs = [q[1] for q in poly]
    return [min(xs), min(zs), max(xs), max(zs)]


def rect_overlap(a, b):
    return max(0.0, min(a[2], b[2]) - max(a[0], b[0])) * max(0.0, min(a[3], b[3]) - max(a[1], b[1]))


def poly_edges(poly):
    return list(zip(poly, poly[1:] + poly[:1]))


def shared_edge(a, b):
    for p, q in poly_edges(a):
        for r, s in poly_edges(b):
            if abs(p[0] - q[0]) < 1e-9 and abs(r[0] - s[0]) < 1e-9:
                if abs(p[0] - r[0]) < 0.05:
                    o = min(max(p[1], q[1]), max(r[1], s[1])) - max(min(p[1], q[1]), min(r[1], s[1]))
                    if o > 0.05:
                        return True
            if abs(p[1] - q[1]) < 1e-9 and abs(r[1] - s[1]) < 1e-9:
                if abs(p[1] - r[1]) < 0.05:
                    o = min(max(p[0], q[0]), max(r[0], s[0])) - max(min(p[0], q[0]), min(r[0], s[0]))
                    if o > 0.05:
                        return True
    return False


COMP = DJ.get('compliance') or {}
RULES = COMP.get('rules', {})
BT_MAX = RULES.get('build_to_m_max', 0.25)
LV_TOL = RULES.get('same_level_m_max', 0.02)
check('compliance layer present', COMP.get('doc') == 'district_frontage_compliance'
      and COMP.get('schema_version') == 1)
check('compliance rules declare build-to and level tolerances', BT_MAX > 0 and LV_TOL > 0)
check('compliance covers all 8 owned chunks',
      len(COMP.get('chunks', [])) == 8 and set(r['chunk'] for r in COMP['chunks']) == set(c['id'] for c in chunks))
controls = [r for r in COMP['chunks'] if r.get('role') == 'control']
audited = [r for r in COMP['chunks'] if r.get('role') == 'audited']
hero_ids = set(COMP.get('hero_envelope', {}).get('chunks', []))
check('four hero chunks are recorded as control', len(controls) == 4 and set(r['chunk'] for r in controls) == hero_ids)
check('four generated chunks are audited', len(audited) == 4)
check('every control row is geometry_unchanged',
      all(r.get('geometry_unchanged') is True for r in controls))
check('every audited row is not marked unchanged',
      all(r.get('geometry_unchanged') is False for r in audited))
check('hero envelope matches the four authored chunks',
      COMP['hero_envelope']['rect_xz'] == [-128.0, -128.0, 128.0, 128.0])
hrec = [c for c in DJ['footprint']['chunks'] if c['id'] in hero_ids]
check('hero chunk rects stay on the 128 m grid and unchanged',
      len(hrec) == 4 and all(c['rect_xz'] == [c['coord'][0] * 128, c['coord'][1] * 128,
                                              (c['coord'][0] + 1) * 128, (c['coord'][1] + 1) * 128]
                             for c in hrec))
check('hero detail rows stay dressing-only with no recipe',
      all(r['detail_mode'] == 'retained_dressing_only' and not r['recipes']
          for r in DJ['detail']['chunks'] if r['chunk'] in hero_ids))

# recompute the hero-envelope intersection for every new district object
HERO_R = COMP['hero_envelope']['rect_xz']
hero_hits = []
for p in parcels:
    a = rect_overlap(rect_of_poly([tuple(q) for q in p['polygon_xz']]), HERO_R)
    if a > 1e-9:
        hero_hits.append((p['id'], round(a, 3)))
for d in DJ.get('door_sockets', []):
    if HERO_R[0] <= d['pos'][0] < HERO_R[2] and HERO_R[1] <= d['pos'][2] < HERO_R[3]:
        hero_hits.append((d['id'], 0.0))
for r in COMP['chunks']:
    for p in r.get('parcels', []):
        for b in p['frontage']:
            for pt in b['edge']:
                if HERO_R[0] <= pt[0] < HERO_R[2] and HERO_R[1] <= pt[1] < HERO_R[3]:
                    hero_hits.append((b['surface_id'], 0.0))
for o in DJ['open_space']:
    a = rect_overlap(rect_of_poly([tuple(q) for q in o['polygon_xz']]), HERO_R)
    if a > 1e-9:
        hero_hits.append((o['id'], round(a, 3)))
for s in DJ['detail']['streets']:
    a = rect_overlap(rect_of_poly([tuple(q) for q in s['polygon_xz']]), HERO_R)
    if a > 1e-9:
        hero_hits.append((s['id'], round(a, 3)))
check('no parcel, socket, band, open space or street intersects the hero envelope',
      not hero_hits, str(hero_hits))

EV = os.path.join(REPO, 'captures', 'v027', 'central', 'hero_control_intersection.json')
check('hero control evidence exists', os.path.exists(EV), EV)
if os.path.exists(EV):
    evd = json.load(open(EV))
    check('hero evidence reports zero positive-area intersections',
          evd['total_positive_area_intersections'] == 0 and evd['geometry_unchanged'] is True)
    check('hero evidence lists the four control chunks',
          set(r['chunk'] for r in evd['chunks']) == hero_ids)

# align the district control rows with the W0 v0.2.7 hero_controls contract
SURF = os.path.join(PLAN, 'surfaces', 'surfaces.json')
check('W0 v0.2.7 surface contract with hero_controls exists', os.path.exists(SURF), SURF)
if os.path.exists(SURF):
    w0 = json.load(open(SURF)).get('hero_controls', [])
    check('W0 hero controls cover the same four chunks',
          len(w0) == 4 and {h.get('chunk_id') for h in w0} == hero_ids)
    check('W0 hero controls stay geometry_unchanged with no emitted surfaces',
          all(h.get('geometry_unchanged') is True and h.get('surfaces_emitted') is False for h in w0))
    check('district control rows mirror W0 surfaces_emitted=false',
          all(r.get('surfaces_emitted') is False and r.get('owner_ids') == ['w0', 'd2'] for r in controls))
    check('district hero envelope cites the W0 hero_controls document',
          COMP.get('hero_envelope', {}).get('w0_hero_controls_ref', '').endswith('surfaces/surfaces.json#hero_controls'))
    if os.path.exists(EV):
        check('hero evidence mirrors the W0 hero control rows',
              evd.get('w0_alignment', {}).get('district_rows_mirror_w0') is True
              and len(evd.get('w0_alignment', {}).get('rows', [])) == 4)

# owned frontage surfaces
def owned_surface(sid):
    for s in DJ['detail']['streets']:
        for part in s.get('section', {}).get('parts', []):
            if part.get('surface_id') == sid:
                kind = 'service' if part['role'].startswith('service') else 'public'
                if part['role'] == 'carriageway' or part['role'] == 'service_carriageway':
                    kind = 'carriageway'
                return {'edges': [part.get('edge_xz')], 'level': part['level_y_m'], 'kind': kind}
    for o in DJ['open_space']:
        if o['id'] == sid and o.get('frontage_surface'):
            kind = 'service' if o['use'] in ('service_apron',) else 'public'
            return {'edges': o.get('frontage_edges', []), 'level': o['level_y_m'], 'kind': kind}
    return None


STREET_IDS = set(s['id'] for s in DJ['detail']['streets'])
check('no new street was added',
      STREET_IDS == {'hk026:proposed_surface:central_commercial_street',
                     'hk026:proposed_surface:central_service_lane'})

sockets = {d['id']: d for d in DJ.get('door_sockets', [])}
check('19 door sockets recorded', len(sockets) == 19, '%d' % len(sockets))
check('every door socket names an owned surface and a parcel',
      all(owned_surface(d['surface_id']) is not None and any(p['id'] == d['parcel_id'] for p in parcels)
          for d in sockets.values()))
check('every door socket is same-level', all(d.get('same_level') is True for d in sockets.values()))

DPS = {p['id']: p for p in DJ['detail']['parcels']}
DCH = {r['chunk']: r for r in DJ['detail']['chunks']}
chunk_by_id = {c['id']: c for c in DJ['footprint']['chunks']}
metrics_doc = json.load(open(os.path.join(REPO, 'captures', 'v027', 'central', 'compliance_metrics.json')))

# 1 m fallback grid, same rule as the builder
CORRIDORS = []
for e in S['edges']:
    half = e['width_m'] / 2.0 + (3.0 if e['mode'] in ('road', 'tram') else 1.0)
    pts = [(c[0], c[2]) for c in e['controls_x_y_z_m']]
    CORRIDORS.append((pts, half, rect_of_poly(pts)))

LOT_RECTS = {}
for c in BL['chunks']:
    if c['district'] != name:
        continue
    for l in c['lots']:
        cx, cz = l['center']; sx, sz = l['size']
        LOT_RECTS[(c['cx'], c['cz'], l['id'])] = (cx - sx / 2, cz - sz / 2, cx + sx / 2, cz + sz / 2, l)

OPEN_POLY = [(o['id'], [tuple(q) for q in o['polygon_xz']]) for o in DJ['open_space']]
STREET_POLY = [(s['id'], [tuple(q) for q in s['polygon_xz']]) for s in DJ['detail']['streets']]
PARCEL_POLY = [(p['id'], [tuple(q) for q in p['polygon_xz']]) for p in parcels]
PARCEL_BY_ID = {p['id']: p for p in parcels}


def owner_at(x, z, ccx, ccz, after, cr):
    for pts, half, bb in cr:
        if not (bb[0] - half - 1 <= x <= bb[2] + half + 1 and bb[1] - half - 1 <= z <= bb[3] + half + 1):
            continue
        if min(seg_dist((x, z), a, b)[0] for a, b in zip(pts, pts[1:])) <= half:
            return True
    for (lcx, lcz, lid), r in LOT_RECTS.items():
        if (lcx, lcz) == (ccx, ccz) and r[0] <= x < r[2] and r[1] <= z < r[3]:
            return True
    if after:
        for pid, poly in PARCEL_POLY:
            if point_in((x, z), poly):
                return True
        for oid, poly in OPEN_POLY:
            if point_in((x, z), poly):
                return True
        for sid, poly in STREET_POLY:
            if point_in((x, z), poly):
                return True
    return False


def fallback_pct(ccx, ccz, after):
    cr = [c for c in CORRIDORS
          if rect_overlap(c[2], [ccx * 128, ccz * 128, (ccx + 1) * 128, (ccz + 1) * 128]) > 0]
    total = ownedc = 0
    x = ccx * 128 + 0.5
    while x < (ccx + 1) * 128:
        z = ccz * 128 + 0.5
        while z < (ccz + 1) * 128:
            total += 1
            if owner_at(x, z, ccx, ccz, after, cr):
                ownedc += 1
            z += 1.0
        x += 1.0
    return round(100.0 * (1.0 - ownedc / total), 2)


for r in audited:
    cid = r['chunk']
    ccx, ccz = r['coord']
    prows = r.get('parcels', [])
    check('audited chunk records parcels or a declared blocker ' + cid,
          bool(prows) or any(b.get('chunk') == cid or cid in b.get('chunk', '') for b in COMP.get('blockers', [])),
          '%d parcels' % len(prows))
    per_ok = True
    band_total = 0.0
    served = 0.0
    doors = 0
    for p in prows:
        poly = [tuple(q) for q in PARCEL_BY_ID[p['parcel']]['polygon_xz']]
        detail_row = DPS.get(p['parcel'], {})
        if not (p['recipe'] in ('crescent_podium', 'stepped_terrace', 'perforated_megablock', 'recessed_service_base')
                and p['recipe'] == detail_row.get('recipe_id') and DCH[cid]['disposition'] == 'reworked'):
            per_ok = False
        if not (p['support']['level_y_m'] == p['levels_m'][0]):
            per_ok = False
        front = p.get('frontage', [])
        if not front:
            per_ok = False
        perim = sum(seg_len(a, b) for a, b in poly_edges(poly))
        covered = 0.0
        for b in front:
            sd = owned_surface(b['surface_id'])
            if sd is None or sd['kind'] == 'carriageway':
                per_ok = False
                continue
            if abs(b['length_m'] - seg_len(b['edge'][0], b['edge'][1])) > 0.01:
                per_ok = False
            if abs(b['level_y_m'] - sd['level']) > LV_TOL:
                per_ok = False
            if abs(p['levels_m'][0] - sd['level']) > LV_TOL:
                per_ok = False
            # build-to: the face must be collinear with a declared surface edge
            bt = 1e9
            for se in sd['edges']:
                if se is None:
                    continue
                a, b2 = tuple(se[0]), tuple(se[1])
                if point_on(b['edge'][0], a, b2, 0.30) and point_on(b['edge'][1], a, b2, 0.30):
                    bt = min(bt, max(line_dist(b['edge'][0], a, b2), line_dist(b['edge'][1], a, b2)))
            if bt > BT_MAX:
                per_ok = False
            # band endpoints must sit on the parcel boundary
            for pt in b['edge']:
                if min(seg_dist(tuple(pt), a, b2)[0] for a, b2 in poly_edges(poly)) > 0.06:
                    per_ok = False
            for did in b['doors']:
                if did not in sockets:
                    per_ok = False
                else:
                    d = sockets[did]
                    if d['surface_id'] != b['surface_id'] or abs(d['pos'][1] - b['level_y_m']) > LV_TOL:
                        per_ok = False
                    if not point_on((d['pos'][0], d['pos'][2]), tuple(b['edge'][0]), tuple(b['edge'][1]), 0.06):
                        per_ok = False
            covered += b['length_m']
            band_total += b['length_m']
            n = len(b['doors'])
            doors += n
            if sd['kind'] == 'public' and b['frontage_condition'] == 'arcade' and n:
                served += b['length_m']
            elif n:
                served += min(b['length_m'], 8.0 * n)
        for e in p.get('rear_edges', []):
            covered += seg_len(tuple(e['edge'][0]), tuple(e['edge'][1]))
        if abs(perim - covered) > 0.25:
            per_ok = False
        if p.get('status') != 'compliant':
            per_ok = False
        if p.get('party_walls'):
            per_ok = False
        check('parcel audit complete ' + p['parcel'].split(':')[-1], per_ok)
    # no parcel-to-parcel party wall is claimed, and none exists
    for i in range(len(prows)):
        for j in range(i + 1, len(prows)):
            a = [tuple(q) for q in [x for x in parcels if x['id'] == prows[i]['parcel']][0]['polygon_xz']]
            b = [tuple(q) for q in [x for x in parcels if x['id'] == prows[j]['parcel']][0]['polygon_xz']]
            check('no undeclared party wall %s/%s' % (prows[i]['parcel'].split(':')[-1],
                                                      prows[j]['parcel'].split(':')[-1]),
                  not shared_edge(a, b) and not prows[i]['party_walls'])
    check('audited frontage total recomputes ' + cid, abs(r['frontage_bands_m'] - band_total) <= 0.01,
          '%.2f vs %.2f' % (r['frontage_bands_m'], band_total))
    check('audited served frontage recomputes ' + cid,
          abs(r['served_frontage_m'] - served) <= 0.01 and
          abs(r['served_frontage_pct'] - (round(100.0 * served / band_total, 2) if band_total else 0.0)) <= 0.01)
    check('audited door count recomputes ' + cid, r['doors'] == doors, '%d vs %d' % (r['doors'], doors))
    check('no unserved public frontage ' + cid, r['longest_unserved_public_frontage_m'] == 0.0,
          '%.2f m' % r['longest_unserved_public_frontage_m'])
    lv = set()
    sil = set()
    for p in prows:
        for y in p['levels_m']:
            if abs(y - 0.1) > LV_TOL:
                lv.add(round(y, 2))
        sil.add([x for x in parcels if x['id'] == p['parcel']][0]['silhouette'])
    for (lcx, lcz, lid), rr in LOT_RECTS.items():
        if (lcx, lcz) != (ccx, ccz):
            continue
        if not any(point_in(tuple(rr[4]['center']), [tuple(q) for q in pp['polygon_xz']]) for pp in parcels):
            sil.add(rr[4]['archetype'])
    check('audited level changes recompute ' + cid, r['level_changes'] == len(lv),
          '%d vs %d' % (r['level_changes'], len(lv)))
    check('audited silhouettes recompute ' + cid, set(r['silhouettes']) == sil,
          '%s vs %s' % (sorted(r['silhouettes']), sorted(sil)))
    check('audited fallback share recomputes ' + cid,
          abs(r['fallback_share_pct']['after_audited'] - fallback_pct(ccx, ccz, True)) <= 0.02,
          '%s vs %s' % (r['fallback_share_pct']['after_audited'], fallback_pct(ccx, ccz, True)))

# street specifics
SC = COMP.get('street_compliance', {})
hs = SC.get('hotel_street', {})
sl = SC.get('service_lane', {})
hs_def = [s for s in DJ['detail']['streets'] if s['id'].endswith('central_commercial_street')][0]
sl_def = [s for s in DJ['detail']['streets'] if s['id'].endswith('central_service_lane')][0]
check('hotel street keeps 10 m and two 2 m walks',
      hs.get('width_m') == 10.0 and sum(p['width_m'] for p in hs_def['section']['parts']) == 10.0
      and [p['width_m'] for p in hs_def['section']['parts'] if p['role'] == 'sidewalk'] == [2.0, 2.0])
check('service lane keeps 6 m and two 1 m service walks',
      sl.get('width_m') == 6.0 and sum(p['width_m'] for p in sl_def['section']['parts']) == 6.0
      and [p['width_m'] for p in sl_def['section']['parts'] if p['role'] == 'service_walk'] == [1.0, 1.0])
check('hotel street serves 7 doors on both walks',
      hs.get('doors') == 7 and hs.get('frontage_m') == 70.0 and hs.get('same_level') is True)
check('service lane serves 2 loading doors at one level',
      sl.get('doors') == 2 and sl.get('frontage_m') == 52.0 and sl.get('same_level') is True)
check('service lane keeps no hotel glazing',
      all(c == 'service' for c in sl_def['frontage_conditions'].values()))
check('service lane keeps 6 service elements and 3 lamps',
      len(DJ['detail']['service_elements']) == 6
      and len([e for e in DJ['detail']['service_elements']
               if e['kind'] == 'flush_vent' and e['id'].startswith('hk026:vent:central:service_block')]) == 3
      and len([l for l in DJ['detail']['lights'] if l['surface'] == sl_def['id']]) == 3)
check('hotel street keeps the MOTEL axis and the opposed sign pair',
      hs_def['axis']['x_m'] == -55.0 and hs.get('sign_pair') == ['hk026:sign:central:red_24h',
                                                                'hk026:sign:central:blue_hotel'])

BLK = COMP.get('blockers', [])
check('generator blockers are declared with an owner',
      len(BLK) >= 3 and all(b.get('id') and b.get('owner') and b.get('issue') for b in BLK))
check('blocker for the parcel-less chunk 0,-2 is declared',
      any('0,-2' in b.get('chunk', '') for b in BLK))
check('legacy frontage baseline still cites the four generated chunks',
      set(COMP['metrics']['legacy_baseline']['per_chunk']) == {'-1,-2', '0,-2', '-1,1', '0,1'})
check('compliance metrics evidence matches the district copy',
      metrics_doc['by_chunk'] == COMP['metrics']['by_chunk']
      and metrics_doc['district_after'] == COMP['metrics']['district_after'])
check('district after metric sums the four audited chunks',
      COMP['metrics']['district_after']['doors'] == sum(r['doors'] for r in audited)
      and COMP['metrics']['district_after']['frontage_bands_m'] == round(sum(r['frontage_bands_m'] for r in audited), 3))

print('')
print('%s: %d checks, %d failed' % (DISTRICT, COUNT[0], len(FAILS)))
if FAILS:
    print('failed: ' + ', '.join(FAILS))
sys.exit(1 if FAILS else 0)
