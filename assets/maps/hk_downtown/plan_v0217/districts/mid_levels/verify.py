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
CHUNKS_BY_ID = {c['id']: c for c in S['chunks']}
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

# ---------------------------------------------------------------- leg B closure (proposed structure)
wall = None
for s in DJ.get('structures', []):
    if s.get('kind') == 'retaining_wall' and s.get('alignment') == 'L-border leg B':
        wall = s
check('leg B retaining wall is recorded', wall is not None,
      wall['id'] if wall else 'hk026:proposed_structure:d5_leg_b_retaining_wall')
if wall:
    pl = [tuple(q) for q in wall['polyline_xz']]
    check('leg B wall lies on x=384', all(abs(q[0] - 384.0) < 1e-9 for q in pl), str(pl))
    check('leg B wall spans z[256,384)',
          abs(pl[0][1] - 256.0) < 1e-9 and abs(pl[-1][1] - 384.0) < 1e-9, str(pl))
    check('leg B wall length is 128 m',
          abs(math.hypot(pl[-1][0] - pl[0][0], pl[-1][1] - pl[0][1]) - wall['length_m']) <= 0.05,
          '%.3f' % math.hypot(pl[-1][0] - pl[0][0], pl[-1][1] - pl[0][1]))
    check('leg B wall height equals the terrace step',
          abs((wall['top_y_m'] - wall['base_y_m']) - wall['height_m']) <= 0.05,
          '%.2f' % (wall['top_y_m'] - wall['base_y_m']))
    check('leg B wall step is 5.9 m', abs(wall['height_m'] - 5.9) <= 0.01, '%.2f' % wall['height_m'])
    check('leg B wall start and end XYZ match the alignment',
          wall['start_xyz'] == [384.0, 6.0, 256.0] and wall['end_xyz'] == [384.0, 6.0, 384.0],
          '%s %s' % (wall['start_xyz'], wall['end_xyz']))
    check('leg B wall is owned by d5', wall['owner'] == 'd5' and wall['district'] == name,
          '%s/%s' % (wall['owner'], wall['district']))
    check('leg B wall is an unbroken proposal',
          wall['openings'] == [] and wall['ports'] == [] and wall['port_possible'] is False)
    check('leg B wall is marked as a design proposal',
          wall['elevation_basis'] == 'design_proposal' and wall['status'] == 'proposed')
    check('leg B wall is not a frozen structure',
          not any(s['id'] == wall['id'] for s in S['structures']))
    # recompute the claim: no frozen edge crosses x=384 inside z[256,384)
    cross = []
    for e in S['edges']:
        c = e['controls_x_y_z_m']
        for a, b in zip(c, c[1:]):
            if (a[0] - 384.0) * (b[0] - 384.0) < 0:
                t = (384.0 - a[0]) / (b[0] - a[0])
                z = a[2] + (b[2] - a[2]) * t
                if 256.0 <= z < 384.0:
                    cross.append('%s@z=%.2f' % (e['id'].split(':')[-1], z))
    check('no frozen edge crosses leg B', not cross, ', '.join(cross))
    check('the district records zero edges crossing leg B',
          wall['verification']['edges_crossing_leg_b'] == len(cross), str(len(cross)))
    on_leg = [q['id'] for q in P['ports']
              if abs(q['pos'][0] - 384.0) <= 2.0 and 256.0 <= q['pos'][2] < 384.0]
    check('no port sits on leg B', not on_leg, ', '.join(on_leg))
    check('the district records zero ports on leg B', wall['verification']['ports_on_leg_b'] == len(on_leg))

east = [s for s in S['structures'] if s['id'] == 'hk026:structure:ml_east_retaining_wall']
check('frozen east retaining wall exists', len(east) == 1)
if east:
    ep = [tuple(q) for q in east[0]['polyline_xz']]
    check('frozen east wall covers leg C only', ep == [(384.0, 384.0), (896.0, 384.0)], str(ep))
    check('frozen east wall does not cover leg B',
          not any(abs(q[0] - 384.0) < 1e-9 and q[1] < 384.0 for q in ep), str(ep))
west = [s for s in S['structures'] if s['id'] == 'hk026:structure:ml_west_retaining_wall']
check('frozen west retaining wall exists', len(west) == 1)
if west and wall:
    check('leg B wall profile matches the frozen west wall',
          abs(west[0]['base_y_m'] - wall['base_y_m']) <= 0.05 and
          abs(west[0]['top_y_m'] - wall['top_y_m']) <= 0.05 and
          abs(west[0]['thickness_m'] - wall['thickness_m']) <= 0.05)
legb = [l for l in DJ['border_audit']['legs'] if l['leg'] == 'B']
check('border audit declares leg B', len(legb) == 1)
if legb:
    check('border audit leg B has zero ports', legb[0]['ports'] == [])
    check('border audit leg B declares no possible port', legb[0].get('port_possible') is False)
    check('border audit leg B points at the wall', legb[0].get('structure') == (wall['id'] if wall else None),
          str(legb[0].get('structure')))
    check('border audit leg B step is 5.9 m', abs(legb[0].get('step_m', 0) - 5.9) <= 0.01)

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

# ---------------------------------------------------------------- F2 port signature copy
SRC_PORTS = [p for p in P['ports'] if name in (p['owner_district'], *p['affected_districts'])]
check('district port copy keeps every bound port in ports.json revision-2 order',
      [p['id'] for p in DJ['ports']] == [p['id'] for p in SRC_PORTS],
      '%d vs %d' % (len(DJ['ports']), len(SRC_PORTS)))
for sp in SRC_PORTS:
    dp = next((p for p in DJ['ports'] if p['id'] == sp['id']), None)
    tag = sp['id'].split(':')[-1]
    check('port copy status/signed_by/signed_at ' + tag,
          dp is not None and dp['status'] == sp['status'] and dp['signed_by'] == sp['signed_by']
          and dp['signed_at'] == sp['signed_at'],
          '' if dp is None else '%s %s %s' % (dp['status'], dp['signed_by'], dp['signed_at']))
    same = dp is not None and all(dp[k] == sp[k] for k in ('pos', 'tangent', 'yaw_deg', 'grade_pct', 'clear_width_m'))
    check('port copy pos/tangent/yaw/grade/width ' + tag, same,
          '' if same else 'copy differs from ports.json')

# ---------------------------------------------------------------- F2.1 crossing tests, both directions
def _dist3(a, b):
    return math.dist(a, b) if a and b else 999.0

def _passes(direction):
    return direction.get('pass') is True or ((direction.get('checks') or {}).get('pass') is True)

for sp in SRC_PORTS:
    src_t = sp.get('crossing_test')
    if not src_t:
        continue
    dp = next((p for p in DJ['ports'] if p['id'] == sp['id']), None)
    cp = (dp or {}).get('crossing_test')
    tag = sp['id'].split(':')[-1]
    check('port copy carries crossing_test ' + tag, isinstance(cp, dict), 'missing')
    if not isinstance(cp, dict):
        continue
    check('crossing_test id matches crossing_test_id ' + tag,
          cp.get('id') == sp.get('crossing_test_id') == src_t.get('id'))
    check('crossing_test verdict passes ' + tag,
          cp.get('verdict') == 'pass' and src_t.get('verdict') == 'pass')
    if cp.get('directions'):
        check('crossing_test declares both directions ' + tag,
              set(cp['directions']) == {'owner_to_neighbour', 'neighbour_to_owner'})
    for direction_name, mirror_name in (('owner_to_neighbour', 'neighbour_to_owner'),
                                       ('neighbour_to_owner', 'owner_to_neighbour')):
        d = cp.get(direction_name) or {}
        m = cp.get(mirror_name) or {}
        sd = src_t.get(direction_name) or {}
        check('crossing direction present ' + tag + ' ' + direction_name, bool(d))
        if not d:
            continue
        check('crossing direction passes ' + tag + ' ' + direction_name, _passes(d))
        check('crossing direction keeps the ports.json stations ' + tag + ' ' + direction_name,
              abs(float(d.get('approach_station_m', 0)) - float(sd.get('approach_station_m', 0))) <= 1e-6
              and abs(float(d.get('exit_station_m', 0)) - float(sd.get('exit_station_m', 0))) <= 1e-6)
        check('crossing direction keeps the ports.json approach/exit ' + tag + ' ' + direction_name,
              _dist3(d.get('approach_pos'), sd.get('approach_pos')) <= 1e-4
              and _dist3(d.get('exit_pos'), sd.get('exit_pos')) <= 1e-4)
        run = d.get('run_m')
        span = abs(float(d.get('exit_station_m', 0)) - float(d.get('approach_station_m', 0)))
        check('crossing run is positive and equals the station span ' + tag + ' ' + direction_name,
              isinstance(run, (int, float)) and run > 0 and abs(run - span) <= 1e-6,
              'run=%r span=%.4f' % (run, span))
        check('crossing stations stay within 12 m of the port ' + tag + ' ' + direction_name,
              abs(float(d.get('approach_station_m', 0)) - sp['station_m']) <= 12.0 + 1e-6
              and abs(float(d.get('exit_station_m', 0)) - sp['station_m']) <= 12.0 + 1e-6)
        if d.get('from_district') is not None:
            start_side = sp['owner_district'] if direction_name == 'owner_to_neighbour' else (sp.get('affected_districts') or [None])[0]
            pair = {sp.get('owner_district')} | set(sp.get('affected_districts') or [])
            check('crossing direction starts in the right district ' + tag + ' ' + direction_name,
                  d.get('direction') == direction_name and d.get('from_district') == start_side
                  and {d.get('from_district'), d.get('to_district')} == pair)
        check('crossing direction is the reciprocal of its mirror ' + tag + ' ' + direction_name,
              _dist3(d.get('approach_pos'), m.get('exit_pos')) <= 0.05
              and _dist3(d.get('exit_pos'), m.get('approach_pos')) <= 0.05
              and abs(float(d.get('approach_station_m', 0)) - float(m.get('exit_station_m', 0))) <= 1e-6
              and abs(float(d.get('exit_station_m', 0)) - float(m.get('approach_station_m', 0))) <= 1e-6)
        if src_t.get('source') == 'district_crossing_test':
            witnesses = {row.get('district') for row in (sd.get('evidence') or [])}
            check('ports.json crossing evidence covers both districts ' + tag + ' ' + direction_name,
                  ({sp.get('owner_district')} | set(sp.get('affected_districts') or [])) <= witnesses
                  and 'crossing_test' in {row.get('kind') for row in (sd.get('evidence') or [])})

# ---------------------------------------------------------------- 16 chunk detail rows
DET = DJ.get('chunk_detail', [])
check('chunk detail has one row per owned chunk', len(DET) == len(chunks), '%d rows' % len(DET))
REQ_RECIPES = {'crescent_podium', 'stepped_terrace', 'perforated_megablock', 'recessed_service_base'}
DET_BY_CHUNK = {d['chunk']: d for d in DET}
built = 0
painted = 0
for c in chunks:
    d = DET_BY_CHUNK.get(c['id'])
    x, z = c['coord'][0] * 128, c['coord'][1] * 128
    check('chunk detail row exists ' + c['id'].split(':')[-1], d is not None)
    if not d:
        continue
    check('chunk detail rect matches coord ' + c['id'].split(':')[-1],
          d['rect_xz'] == [x, z, x + 128, z + 128], str(d['rect_xz']))
    check('chunk detail rectangle label ' + c['id'].split(':')[-1],
          d['rectangle'] == ('A' if z == 256 else 'B'), d['rectangle'])
    if d['building']:
        built += 1
        par = next((p for p in DJ['parcels'] if p['id'] == d['building']), None)
        check('chunk detail building exists ' + c['id'].split(':')[-1], par is not None, str(d['building']))
        if par:
            check('chunk detail building sits in its chunk ' + c['id'].split(':')[-1],
                  all(x <= q[0] <= x + 128 and z <= q[1] <= z + 128 for q in par['polygon_xz']))
            check('chunk detail recipe is a W3 kit id ' + c['id'].split(':')[-1], d['recipe'] in REQ_RECIPES, d['recipe'])
            check('chunk detail lower door at 0.1 m ' + c['id'].split(':')[-1], abs(d['lower_door_xyz'][1] - 0.1) <= 1e-9)
            check('chunk detail upper door at 6.0 m ' + c['id'].split(':')[-1], abs(d['upper_door_xyz'][1] - 6.0) <= 1e-9)
            check('chunk detail two street levels ' + c['id'].split(':')[-1],
                  abs((d['upper_door_xyz'][1] - d['lower_door_xyz'][1]) - 5.9) <= 1e-9)
            check('chunk detail stepped foundation ' + c['id'].split(':')[-1],
                  d['foundation']['bottom_y_m'] == -8.0 and d['foundation']['step_y_m'] == 0.1
                  and d['foundation']['top_y_m'] == 6.0 and d['foundation']['stepped'] is True)
            check('chunk detail retaining edge ' + c['id'].split(':')[-1],
                  d['retaining_wall']['base_y_m'] == 0.1 and d['retaining_wall']['top_y_m'] == 6.0
                  and d['retaining_wall']['thickness_m'] == 1.2 and d['retaining_wall']['openings'] == 1)
            check('chunk detail dock is 6 m at 0.1 m ' + c['id'].split(':')[-1],
                  d['service_dock']['width_m'] == 6.0 and d['service_dock']['level_y_m'] == 0.1)
    else:
        painted += 1
        check('open-space chunk stays building-free ' + c['id'].split(':')[-1],
              d['disposition'] == 'public_open_space' and d['recipe'] == 'terrace_park', d['recipe'])
check('12 two-level buildings across 12 reworked chunks', built == 12 and painted == 4, '%d/%d' % (built, painted))
check('parcel count matches the detailed buildings', len(DJ['parcels']) == built, '%d' % len(DJ['parcels']))

# ---------------------------------------------------------------- service lanes and ramps
LANES = DJ.get('service_lanes', [])
check('three lower service lanes', len(LANES) == 3, '%d' % len(LANES))


def seg_dist2d(p, a, b):
    return seg_dist(p, a, b)[0]


for ln in LANES:
    tag = ln['id'].split(':')[-1]
    check('service lane width is 6 m ' + tag, ln['width_m'] == 6.0)
    check('service lane sits at 0.1 m ' + tag, ln['level_y_m'] == 0.1)
    check('service lane stays inside the footprint ' + tag,
          all(inside(q[0], q[1], DJ['footprint']['bounds']) for q in ln['polyline_xz']))
    check('service lane does not cross leg B ' + tag,
          not any(q[0] >= 384.0 and 256.0 <= q[1] < 384.0 for q in ln['polyline_xz']))
    rp = ln['ramp']
    run = math.hypot(rp['polyline_xz'][-1][0] - rp['polyline_xz'][0][0],
                     rp['polyline_xz'][-1][1] - rp['polyline_xz'][0][1])
    check('service ramp run is 72 m ' + tag, abs(run - 72.0) <= 0.05, '%.2f' % run)
    check('service ramp grade is 8.19 % ' + tag,
          abs(100.0 * (rp['to_y_m'] - rp['from_y_m']) / 72.0 - rp['grade_pct']) <= 0.05,
          '%.4f' % (100.0 * (rp['to_y_m'] - rp['from_y_m']) / 72.0))
    check('service ramp climbs 0.1 to 6.0 m ' + tag, rp['from_y_m'] == 0.1 and rp['to_y_m'] == 6.0)
    check('service ramp stays inside the footprint ' + tag,
          all(inside(q[0], q[1], DJ['footprint']['bounds']) for q in rp['polyline_xz']))
    check('service lane is not on leg B ' + tag, not any(
        a[0] == b[0] == 384.0 and 256.0 <= min(a[1], b[1]) < 384.0
        for a, b in zip(ln['polyline_xz'], ln['polyline_xz'][1:])))
    # every building door must meet its lane (or its own short dock) within 3 m
    docked = []
    for d in DET:
        if d.get('building') and d['service_dock'] and d['service_dock']['connects_to'] == ln['id']:
            end = d['service_dock']['polyline_xz'][-1]
            near = min(seg_dist2d(tuple(end), tuple(a), tuple(b))
                       for a, b in zip(ln['polyline_xz'], ln['polyline_xz'][1:]))
            docked.append(near <= 3.0)
            door = d['lower_door_xyz']
            if d['service_dock']['polyline_xz']:
                first = d['service_dock']['polyline_xz'][0]
                docked.append(math.hypot(door[0] - first[0], door[2] - first[1]) <= 3.0)
    check('every docked building meets its lane ' + tag, bool(docked) and all(docked), '%d joins' % len(docked))

# ---------------------------------------------------------------- recipes and cost
RECIPES = DJ.get('recipes', [])
check('recipe table covers every building', len(RECIPES) == built, '%d rows' % len(RECIPES))
for r in RECIPES:
    check('recipe id is a W3 kit id ' + r['parcel'].split(':')[-1], r['recipe'] in REQ_RECIPES, r['recipe'])
    check('recipe keeps a 0.1/6.0 m level pair ' + r['parcel'].split(':')[-1], r['levels_m'] == [0.1, 6.0])
    check('recipe cost is positive ' + r['parcel'].split(':')[-1], r['high_tris'] > 0 and r['hlod_tris'] > 0)
CO = DJ.get('cost', {})
check('cost splits both footprint rectangles', set(CO.get('rectangles', {})) == {'A', 'B'})
check('cost total buildings equals the building count', CO.get('total', {}).get('buildings') == built)
check('cost high triangles equal the recipe sum',
      CO.get('total', {}).get('high_tris') == sum(r['high_tris'] for r in RECIPES))
check('cost HLOD triangles equal the recipe sum',
      CO.get('total', {}).get('hlod_tris') == sum(r['hlod_tris'] for r in RECIPES))
check('cost batches stay inside the 64-submission budget', CO.get('total', {}).get('batches', 999) <= 64,
      str(CO.get('total', {}).get('batches')))
check('every parcel HLOD stays inside 1500 triangles', CO.get('total', {}).get('max_parcel_hlod_tris', 9999) <= 1500)
for rect in ('A', 'B'):
    exp_b = sum(1 for r in RECIPES if CHUNKS_BY_ID[r['chunk']]['coord'][1] == (2 if rect == 'A' else 3))
    got = CO['rectangles'][rect]
    check('cost rectangle %s building count' % rect, got['buildings'] == exp_b, '%d vs %d' % (got['buildings'], exp_b))
    check('cost rectangle %s triangles sum' % rect,
          got['high_tris'] == sum(r['high_tris'] for r in RECIPES if CHUNKS_BY_ID[r['chunk']]['coord'][1] == (2 if rect == 'A' else 3)))

# ---------------------------------------------------------------- drive replay and elevation transitions
DR = DJ.get('drive_route')
check('drive route recorded', DR is not None)
if DR:
    pts = DR['points_xz']; st = DR['stations_m']; lv = DR['levels_m']
    check('drive route counts agree', len(pts) == len(st) == len(lv), '%d/%d/%d' % (len(pts), len(st), len(lv)))
    check('drive route starts at station 0', st[0] == 0.0)
    check('drive route stations increase', all(b > a for a, b in zip(st, st[1:])))
    rec = [0.0]
    for a, b in zip(pts, pts[1:]):
        rec.append(rec[-1] + math.hypot(b[0] - a[0], b[1] - a[1]))
    check('drive route stations equal measured distances',
          max(abs(x - y) for x, y in zip(st, rec)) <= 0.15,
          'max delta %.3f m' % max(abs(x - y) for x, y in zip(st, rec)))
    check('drive route stays inside the footprint', all(inside(p[0], p[1], DJ['footprint']['bounds']) for p in pts))
    check('drive route descends and climbs 5.9 m',
          lv[0] == 6.0 and min(lv) == 0.1 and lv[-1] == 6.0 and abs((lv[0] - lv[1]) - 5.9) <= 1e-9, str(lv))
    check('drive route declares the engine skip', DR.get('engine_skipped') is True)

# ---------------------------------------------------------------- metrics split by rectangle
BY = DJ.get('metrics', {}).get('by_rectangle', {})
check('metrics split both rectangles', set(BY) == {'A', 'B'})
for rect in ('A', 'B'):
    r = BY.get(rect, {})
    check('metrics rectangle %s bounds' % rect, r.get('bounds') == DJ['footprint']['bounds'][0 if rect == 'A' else 1])
    rows = [x for x in FR if x['district'] == name and (x['chunk'][1] == 2) == (rect == 'A')]
    cov = sum(x['covered_frontage_m'] for x in rows)
    bui = sum(x['buildable_frontage_m'] for x in rows)
    check('rectangle %s blank baseline recomputes' % rect,
          abs(r['longest_blank_eligible_frontage_m']['before_measured'] - max(x['longest_blank_m'] for x in rows)) <= 0.01)
    check('rectangle %s served baseline recomputes' % rect,
          abs(r['pct_frontage_served_by_doors_or_active_uses']['before_measured'] - 100.0 * cov / bui) <= 0.01)
    check('rectangle %s metrics move the right way' % rect,
          r['longest_blank_eligible_frontage_m']['after_proposed'] <= r['longest_blank_eligible_frontage_m']['before_measured']
          and r['pct_frontage_served_by_doors_or_active_uses']['after_proposed'] >= r['pct_frontage_served_by_doors_or_active_uses']['before_measured']
          and r['playable_level_changes']['after_proposed'] >= r['playable_level_changes']['before_measured']
          and r['distinct_silhouettes']['after_proposed'] >= r['distinct_silhouettes']['before_measured']
          and r['public_dead_ends']['after_proposed'] <= r['public_dead_ends']['before_measured'])

# ---------------------------------------------------------------- precision poses
POSES = DJ.get('precision_poses', [])
ids = [p['id'] for p in POSES]
for want in ('backlit_low_angle', 'reverse_service', 'camera_height_walkthrough', 'signs_on', 'signs_off'):
    check('precision pose present ' + want, want in ids)
for p in POSES:
    check('precision pose inside the footprint ' + p['id'], inside(p['pos'][0], p['pos'][2], DJ['footprint']['bounds']),
          str(p['pos']))
    check('precision pose is marked engine-skipped ' + p['id'], p.get('engine_skipped') is True)

# ---------------------------------------------------------------- v0.2.7 W2 frontage / level compliance
SURF = json.load(open(os.path.join(PLAN, 'surfaces', 'surfaces.json')))
MID_SURF = {s['id']: s for s in SURF['surfaces'] if ':mid_levels:' in s['id']}
LS = {s['id']: s for s in DJ.get('level_surfaces', [])}
SUPPORTS = {s['id'] for s in SURF['support_surfaces']}
WALK_KINDS = ('sidewalk', 'threshold', 'public_open_space')
SUPPORTED = {t['id']: t for t in SURF['thresholds']}
DOORS = {d['id']: d for d in SURF['doors']}
COMP = DJ.get('compliance', {})
FC = DJ.get('frontage_compliance', [])
CHUNK_IDS = {c['id'] for c in DJ['footprint']['chunks']}


def poly_edge_len(poly):
    return [math.dist(a, b) for a, b in zip(poly, poly[1:] + poly[:1])]


def boundary_dist(p, poly):
    return min(seg_dist(p, a, b)[0] for a, b in zip(poly, poly[1:] + poly[:1]))


def _orient(x, y, z):
    return (y[0] - x[0]) * (z[1] - x[1]) - (y[1] - x[1]) * (z[0] - x[0])


def seg_seg_dist(a, b, c, d):
    o1, o2, o3, o4 = _orient(a, b, c), _orient(a, b, d), _orient(c, d, a), _orient(c, d, b)
    if ((o1 > 1e-12 and o2 < -1e-12) or (o1 < -1e-12 and o2 > 1e-12)) and \
            ((o3 > 1e-12 and o4 < -1e-12) or (o3 < -1e-12 and o4 > 1e-12)):
        return 0.0
    return min(seg_dist(a, c, d)[0], seg_dist(b, c, d)[0],
               seg_dist(c, a, b)[0], seg_dist(d, a, b)[0])


def outward_of(a, b, poly):
    ex, ez = b[0] - a[0], b[1] - a[1]
    n = math.hypot(ex, ez)
    o = 1.0 if area(poly) > 0 else -1.0
    return (o * ez / n, -o * ex / n)


check('W2 compliance block present', COMP.get('revision') == 'v0.2.7-w2', str(COMP.get('revision')))
check('W2 compliance covers all 16 owned chunks', len(FC) == 16 and {r['chunk'] for r in FC} == CHUNK_IDS, '%d rows' % len(FC))
check('W2 level surfaces are declared', len(DJ.get('level_surfaces', [])) >= 18, '%d' % len(DJ.get('level_surfaces', [])))

# frontage columns and door sockets, parcel by parcel
for p in DJ['parcels']:
    tag = p['id'].split(':')[-1]
    poly = [tuple(q) for q in p['polygon_xz']]
    check('W2 frontage edge declared ' + tag, len(p.get('frontage_edges', [])) == 1)
    if not p.get('frontage_edges'):
        continue
    fe = p['frontage_edges'][0]
    a, b = tuple(fe['from']), tuple(fe['to'])
    check('W2 frontage edge is a parcel boundary edge ' + tag,
          any(boundary_dist(a, [c, d]) <= 1e-6 and boundary_dist(b, [c, d]) <= 1e-6
              for c, d in zip(poly, poly[1:] + poly[:1])), '%s %s' % (a, b))
    check('W2 frontage length matches its edge ' + tag, abs(math.dist(a, b) - fe['length_m']) <= 0.01,
          '%.2f vs %.2f' % (math.dist(a, b), fe['length_m']))
    check('W2 frontage support is a frozen owned walk ' + tag,
          fe['support']['contract'] == 'w0_frozen' and fe['support']['surface_id'] in MID_SURF
          and MID_SURF[fe['support']['surface_id']]['kind'] in WALK_KINDS
          and abs(MID_SURF[fe['support']['surface_id']]['level_y_m'] - 6.0) <= 1e-9,
          fe['support']['surface_id'])
    sw = MID_SURF.get(fe['support']['surface_id'])
    if sw:
        meas = min(seg_seg_dist(a, b, c, d)
                   for c, d in zip(sw['polygon_xz'], sw['polygon_xz'][1:] + sw['polygon_xz'][:1]))
        check('W2 build-to recomputes ' + tag, abs(meas - fe['build_to_m']) <= 0.25,
              '%.2f vs %.2f' % (meas, fe['build_to_m']))
    check('W2 build-to status follows the measured offset ' + tag,
          fe['build_to_status'] == ('on_build_to' if fe['build_to_m'] <= 6.0
                                    else 'set_back' if fe['build_to_m'] <= 25.0 else 'blank'),
          fe['build_to_status'])
    check('W2 frontage level is terrace 6.0 m ' + tag,
          fe['support']['level'] == 'terrace' and abs(fe['support']['y_m'] - 6.0) <= 1e-9)
    check('W2 frontage approach does not climb ' + tag, abs(fe['approach']['climb_m']) <= 1e-9)

    doors = p.get('door_sockets', [])
    check('W2 parcel declares a public and a service socket ' + tag,
          sorted(d['kind'] for d in doors) == ['public', 'service'], str([d['kind'] for d in doors]))
    pub = next((d for d in doors if d['kind'] == 'public'), None)
    svc = next((d for d in doors if d['kind'] == 'service'), None)
    if pub:
        dxz = (pub['xyz'][0], pub['xyz'][2])
        check('W2 public socket sits on the frontage edge ' + tag, seg_dist(dxz, a, b)[0] <= 0.02,
              '%.3f m off' % seg_dist(dxz, a, b)[0])
        check('W2 public socket names its level ' + tag,
              pub['level'] == 'terrace' and abs(pub['y_m'] - 6.0) <= 1e-9 and pub['xyz'][1] == 6.0)
        check('W2 public socket reaches a same-level walk ' + tag,
              pub['same_level'] is True and pub['walk_surface_id'] in MID_SURF
              and abs(MID_SURF[pub['walk_surface_id']]['level_y_m'] - pub['y_m']) <= 1e-9,
              pub['walk_surface_id'])
        check('W2 public socket approach stays level ' + tag, abs(pub['climb_m']) <= 1e-9)
        check('W2 public socket reaches a W0 sidewalk, threshold or named open space ' + tag,
              pub['walk_kind'] in WALK_KINDS, pub['walk_kind'])
        if pub['walk_kind'] == 'threshold':
            th = next((t for t in SURF['thresholds'] if t['surface_id'] == pub['walk_surface_id']), None)
            check('W2 threshold joins a same-level sidewalk ' + tag,
                  th is not None and th['level'] == pub['walk_level']
                  and th['joins_sidewalk'] in MID_SURF
                  and abs(MID_SURF[th['joins_sidewalk']]['level_y_m'] - 6.0) <= 1e-9,
                  '' if th is None else th['joins_sidewalk'])
        check('W2 public socket keeps a jamb ' + tag, pub['edge_clearance_m'] >= 1.4, str(pub['edge_clearance_m']))
    if svc:
        check('W2 service socket names ground 0.1 m ' + tag,
              svc['level'] == 'ground' and abs(svc['y_m'] - 0.1) <= 1e-9 and abs(svc['xyz'][1] - 0.1) <= 1e-9)
        check('W2 service socket reaches a same-level district walk ' + tag,
              svc['same_level'] is True and svc['walk_surface_id'] in LS
              and abs(LS[svc['walk_surface_id']]['level_y_m'] - 0.1) <= 1e-9,
              svc['walk_surface_id'])
        check('W2 service socket keeps the lower door station ' + tag,
              svc['xyz'] == p['lower_door_xyz'], str(svc['xyz']))
        check('W2 service dock joins a declared lane ' + tag,
              any(k.startswith(svc['connects_to_lane']) for k in LS), svc['connects_to_lane'])

# party walls: recompute the claim that no two parcels share a boundary
shared_pairs = []
for i in range(len(DJ['parcels'])):
    for j in range(i + 1, len(DJ['parcels'])):
        A = [tuple(q) for q in DJ['parcels'][i]['polygon_xz']]
        B = [tuple(q) for q in DJ['parcels'][j]['polygon_xz']]
        for a, b in zip(A, A[1:] + A[:1]):
            for c, d in zip(B, B[1:] + B[:1]):
                if boundary_dist(a, [c, d]) <= 0.05 and boundary_dist(b, [c, d]) <= 0.05:
                    shared_pairs.append((DJ['parcels'][i]['id'], DJ['parcels'][j]['id']))
check('W2 no parcel shares a party wall', not shared_pairs, str(shared_pairs))
for p in DJ['parcels']:
    check('W2 party walls empty where no edge is shared ' + p['id'].split(':')[-1],
          p.get('party_walls') == [] and p.get('nearest_parcel_gap_m', 0) > 6.0,
          str(p.get('nearest_parcel_gap_m')))

# level surfaces: inside the footprint, supported, and at a declared level
for ls in DJ.get('level_surfaces', []):
    tag = ls['id'].split(':')[-1]
    poly = [tuple(q) for q in ls['polygon_xz']]
    check('W2 level surface inside the footprint ' + tag,
          all(inside(q[0] + 1e-6, q[1] + 1e-6, DJ['footprint']['bounds']) for q in poly))
    check('W2 level surface support exists ' + tag, ls['support_surface'] in SUPPORTS, ls['support_surface'])
    check('W2 level surface area recomputes ' + tag, abs(area(poly) - ls['area_m2']) <= 1.0,
          '%.1f vs %.1f' % (area(poly), ls['area_m2']))
    check('W2 level surface level matches its datum ' + tag,
          (ls['level'] == 'ground' and abs(ls['level_y_m'] - 0.1) <= 1e-9) or
          (ls['level'] == 'terrace' and abs(ls['level_y_m'] - 6.0) <= 1e-9), ls['level'])
    check('W2 level surface is a district proposal ' + tag, ls['contract'] == 'district_proposed')
    if ls['kind'] == 'service_ramp':
        check('W2 service ramp grade within the ramp limit ' + tag,
              abs(ls['grade_pct']) <= LIM['max_grade_pct']['ramp'], str(ls['grade_pct']))
        check('W2 service ramp rises 0.1 to 6.0 m ' + tag,
              abs(ls['level_y_m'] - 0.1) <= 1e-9 and abs(ls['top_y_m'] - 6.0) <= 1e-9)

# route: every level change is on a stair or a ramp
RT = DJ['route']
check('W2 route legs cover every segment', len(RT['legs']) == len(RT['points_xz']) - 1,
      '%d legs / %d points' % (len(RT['legs']), len(RT['points_xz'])))
wrong_samples = 0
for i, leg in enumerate(RT['legs']):
    dy = RT['levels_m'][i + 1] - RT['levels_m'][i]
    check('W2 route leg records its level change %d' % (i + 1),
          abs(leg['level_change_m'] - dy) <= 0.01, '%.2f vs %.2f' % (leg['level_change_m'], dy))
    ok = abs(dy) <= 1.0 or leg['mode'] in ('stair', 'ramp')
    check('W2 route climbs only on stair or ramp %d' % (i + 1), ok,
          '%s %.2f m' % (leg['mode'], dy))
    if not ok:
        wrong_samples += max(1, int(math.dist(RT['points_xz'][i], RT['points_xz'][i + 1]) / 2.0))
check('W2 route wrong-level samples are zero', wrong_samples == 0, str(wrong_samples))
check('W2 route keeps the two-level pair', min(RT['levels_m']) == 0.1 and max(RT['levels_m']) == 6.0)
pidx = [i for i, p in enumerate(RT['points_xz']) if p == [300, 291]]
check('W2 route descends on the A-lane ramp', len(pidx) >= 2 and
      RT['levels_m'][pidx[0]] == 6.0 and RT['levels_m'][pidx[1]] == 0.1, str(pidx))

# metrics: recompute served frontage, blank runs, fallback and door wrong levels
par_rows = [p['frontage_edges'][0] for p in DJ['parcels']]
elig = sum(r['length_m'] for r in par_rows)
served = sum(r['length_m'] for r in par_rows if r['served'])
check('W2 sidewalk-reaching door count recomputes',
      COMP['metrics']['served_frontage']['doors_reaching_sidewalk'] ==
      sum(1 for p in DJ['parcels'] if p['frontage_edges'][0]['support']['reaches_sidewalk']),
      str(COMP['metrics']['served_frontage']['doors_reaching_sidewalk']))
check('W2 served frontage recomputes', abs(COMP['metrics']['served_frontage']['after_pct'] - 100.0 * served / elig) <= 0.01,
      '%.2f vs %.2f' % (COMP['metrics']['served_frontage']['after_pct'], 100.0 * served / elig))
blank = max([r['length_m'] for r in par_rows if not r['served']] + [0.0])
check('W2 longest blank run recomputes', abs(COMP['metrics']['blank_runs']['after_longest_m'] - blank) <= 0.01,
      '%.2f vs %.2f' % (COMP['metrics']['blank_runs']['after_longest_m'], blank))
wrong_doors = sum(1 for p in DJ['parcels'] for d in p['door_sockets'] if not d['same_level'])
check('W2 door wrong-level count recomputes', wrong_doors == COMP['metrics']['wrong_level']['door_samples_after'],
      '%d' % wrong_doors)

ground_polys = [s['polygon_xz'] for s in DJ['level_surfaces'] if s['level'] == 'ground']
cells = set()
for poly in ground_polys:
    xs = [q[0] for q in poly]
    zs = [q[1] for q in poly]
    x = math.floor(min(xs)) + 0.5
    while x < max(xs):
        z = math.floor(min(zs)) + 0.5
        while z < max(zs):
            if point_in((x, z), poly):
                cells.add((round(x, 1), round(z, 1)))
            z += 1.0
        x += 1.0
unowned = sum(1 for (x, z) in cells
              if not any(abs(s['level_y_m'] - 0.1) <= 1.0 and point_in((x, z), s['polygon_xz'])
                         for s in DJ['level_surfaces']))
check('W2 ground fallback cells are zero', unowned == 0, str(unowned))
check('W2 fallback sample count matches the record', len(cells) == COMP['metrics']['fallback']['ground_cells_sampled'],
      '%d vs %d' % (len(cells), COMP['metrics']['fallback']['ground_cells_sampled']))

# chunk table
for row in FC:
    tag = row['chunk'].split(':')[-1]
    det = next((d for d in DJ['chunk_detail'] if d['chunk'] == row['chunk']), None)
    check('W2 chunk row has a detail row ' + tag, det is not None)
    if det is None:
        continue
    check('W2 chunk disposition agrees ' + tag, row['disposition'] == det['disposition'])
    if row['disposition'] == 'public_open_space':
        check('W2 open-space chunk carries no door row ' + tag, row['door_sockets'] == 0)
    else:
        check('W2 reworked chunk counts its two same-level doors ' + tag,
              row['door_sockets'] == 2 and row['same_level_doors'] == 2 and row['wrong_level_doors'] == 0)
        check('W2 reworked chunk frontage level is terrace ' + tag,
              row['support_level'] == 'terrace' and abs(row['support_y_m'] - 6.0) <= 1e-9)
        p = next(p for p in DJ['parcels'] if p['id'] == row['parcel'])
        check('W2 chunk row mirrors the frontage overlap ' + tag,
              row['walk_overlaps_parcel_m2'] == p['frontage_edges'][0]['approach']['walk_overlaps_parcel_m2'],
              str(row['walk_overlaps_parcel_m2']))

# leg B: unchanged, reserved, zero openings and zero ports
wallb = next((s for s in DJ['structures'] if s['kind'] == 'retaining_wall' and s['alignment'] == 'L-border leg B'), None)
check('W2 leg B wall still reserved', wallb is not None and COMP['leg_b']['structure_id'] == wallb['id'])
if wallb:
    check('W2 leg B wall has zero openings and zero ports',
          wallb['openings'] == [] and wallb['ports'] == [] and COMP['leg_b']['openings'] == 0
          and COMP['leg_b']['ports'] == 0)
    check('W2 leg B wall still 128 m / 5.9 m',
          abs(wallb['length_m'] - 128.0) <= 0.01 and abs(wallb['height_m'] - 5.9) <= 0.01)
    check('W2 leg B wall still not a frozen spine',
          not any(s['id'] == wallb['id'] for s in S['structures']))

# ---------------------------------------------------------------- evidence files
REPO = os.path.abspath(os.path.join(PLAN, '..', '..', '..', '..'))
for rel in DJ.get('captures', {}).get('wave3', []):
    check('evidence file exists ' + os.path.basename(rel), os.path.exists(os.path.join(REPO, rel)), rel)

print('')
print('%s: %d checks, %d failed' % (DISTRICT, COUNT[0], len(FAILS)))
if FAILS:
    print('failed: ' + ', '.join(FAILS))
sys.exit(1 if FAILS else 0)
