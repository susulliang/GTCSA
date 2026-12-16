#!/usr/bin/env python3
import json, os, sys
ROOT='/tmp/w3final'
PLAN=os.path.join(ROOT,'assets/maps/hk_downtown/plan_v026')
S=json.load(open(os.path.join(PLAN,'spines.json')))
P=json.load(open(os.path.join(PLAN,'ports.json')))
DJ={n:json.load(open(os.path.join(PLAN,'districts',n,'district.json'))) for n in ['sheung_wan','central','admiralty','wan_chai','mid_levels']}
NAME={'D1':'sheung_wan','D2':'central','D3':'admiralty','D4':'wan_chai','D5':'mid_levels'}
ENV={d['id'].split(':')[-1]:[[q[0][0],q[0][1],q[1][0],q[1][1]] for q in d['envelopes']] for d in S['districts']}
PORTS={p['id']:p for p in P['ports']}
RECIPES={'crescent_podium','stepped_terrace','perforated_megablock','recessed_service_base'}
MDIR={'longest_blank_eligible_frontage_m':'down','pct_frontage_served_by_doors_or_active_uses':'up','playable_level_changes':'up','distinct_silhouettes':'up','public_dead_ends':'down_or_equal'}
fails=[]
def rows(n):
    j=DJ[n]; r=j.get('chunk_detail') or (j.get('detail') or {}).get('chunks') or []
    out=[]
    for x in r:
        rect=x.get('rect_xz')
        if rect is None and x.get('coord'):
            a,b=x['coord'][0]*128,x['coord'][1]*128; rect=[a,b,a+128,b+128]
        out.append((x,rect))
    return out
def touch(rect,ax,v,lo,hi):
    return ((rect[0]==v or rect[2]==v) and rect[1]<hi and rect[3]>lo) if ax=='x' else ((rect[1]==v or rect[3]==v) and rect[0]<hi and rect[2]>lo)
def edge_cross(e,ax,val,lo,hi):
    pts=[(c[0],c[2]) for c in e['controls_x_y_z_m']]; ai=0 if ax=='x' else 1
    for p,q in zip(pts,pts[1:]):
        d0,d1=p[ai]-val,q[ai]-val
        if d0==0 or d0*d1<0:
            t=0 if d0==d1 else d0/(d0-d1); o=p[1-ai]+(q[1-ai]-p[1-ai])*t
            if lo<=o<=hi: return True
    return False
print('=== PER DISTRICT ===')
for tag,n in NAME.items():
    j=DJ[n]; owned=[c['id'] for c in j['footprint']['chunks']]
    frozen=[c['id'] for c in S['chunks'] if c.get('district')==n]
    rws=rows(n); det={x['chunk'] for x,_ in rws}
    bad_recipe=0
    for x,_ in rws:
        rs=set()
        for k in ('recipe','recipe_id'):
            if x.get(k): rs.add(x[k])
        for e in x.get('recipes') or []:
            if isinstance(e,dict) and e.get('recipe_id'): rs.add(e['recipe_id'])
        rs|=set((x.get('recipe_counts') or {}).keys())
        bad_recipe+=sum(1 for r in rs if r not in RECIPES and not (r=='terrace_park' and x.get('disposition')=='public_open_space' and not x.get('building')))
    route=(j.get('route') or {}); ex=set(route.get('bounds_exempt_indices') or [])
    out=sum(1 for i,p in enumerate(route.get('points_xz') or []) if i not in ex and not any(q[0]<=p[0]<=q[2] and q[1]<=p[1]<=q[3] for q in j['footprint']['bounds']))
    mbad=0
    for k,d in MDIR.items():
        v=j['metrics'].get(k) or {}; a,b=v.get('before_measured'),v.get('after_proposed')
        ok=(b<a if d=='down' else b>a if d=='up' else b<=a)
        mbad+=0 if ok else 1
    pcopies=len(j.get('ports',[]))
    mism=0
    for cp in j.get('ports',[]):
        p=PORTS.get(cp['id'])
        if not p: mism+=1; continue
        for f in ('pos','tangent','yaw_deg','grade_pct','clear_width_m','surface_id','level','mode'):
            if json.dumps(cp.get(f),sort_keys=True)!=json.dumps(p.get(f),sort_keys=True): mism+=1
        if cp.get('status')!='signed' or n not in (cp.get('signed_by') or []): mism+=1
    print(f'{tag} {n:11s} chunks={len(owned)}/{len(frozen)} detail={len(det)}/{len(owned)} copies={pcopies} mism={mism} recipe_bad={bad_recipe} route_out={out} metric_bad={mbad}')
    if sorted(owned)!=sorted(frozen) or len(det)!=len(owned) or mism or bad_recipe or out or mbad: fails.append(tag)
print('=== SIX PAIRS ===')
for a,b in [('D1','D3'),('D3','D4'),('D4','D5'),('D5','D1'),('D1','D2'),('D2','D3')]:
    A,B=NAME[a],NAME[b]
    rec=next((p for p in P['pairs'] if set(p['districts'])=={A,B}),None)
    if rec is None:
        bad=[p['id'] for p in P['ports'] if {p.get('owner_district'),*p.get('affected_districts',[])}=={A,B}]
        print(f'{a}/{b} non-adjacent control ports={len(bad)} -> {"PASS" if not bad else "FAIL"}')
        if bad: fails.append(f'{a}/{b}')
        continue
    br=rec['border']; ax,v=br['axis'],br['value']; lo,hi=br.get('x_range') or br.get('z_range')
    ids=[rec.get(k) for k in ('road_port','primary_walk_port','alternate_walk_port')]; ids=[i for i in ids if i]
    copies=0
    for pid in ids:
        p=PORTS[pid]
        for n in (A,B):
            cp=next((q for q in DJ[n].get('ports',[]) if q['id']==pid),None)
            if cp:
                copies+=1
                for f in ('pos','tangent','yaw_deg','grade_pct','clear_width_m','surface_id','level'):
                    if json.dumps(cp.get(f),sort_keys=True)!=json.dumps(p.get(f),sort_keys=True): fails.append(f'{a}/{b}:{n}:{pid}:{f}')
                if cp.get('status')!='signed' or n not in (cp.get('signed_by') or []): fails.append(f'{a}/{b}:{n}:{pid}:unsigned')
            else:
                bp=next((q for q in DJ[n].get('border_ports',[]) if q['port']==pid),None)
                if not bp: fails.append(f'{a}/{b}:{n}:{pid}:no copy/attestation')
    dr={n:sum(1 for _,r in rows(n) if touch(r,ax,v,lo,hi)) for n in (A,B)}
    ok=all(dr[n]>0 for n in (A,B))
    print(f'{a}/{b} {ax}={v} ports={len(ids)} copies={copies} detail={dr[A]}/{dr[B]} -> {"PASS" if ok else "FAIL"}')
    if not ok: fails.append(f'{a}/{b}:detail')
print('=== FINDINGS ===')
blob=json.dumps([P,json.load(open(os.path.join(PLAN,'schema.json')))])
f1='D3/D4/D5' not in blob and 'D3, D4 and D5' not in blob
print('F1 blanket note absent:',f1)
n2=0
for n,j in DJ.items(): n2+=len(j.get('ports',[]))
print('F2 signed copies:',n2)
edges=[e['id'] for e in S['edges'] if edge_cross(e,'x',384.0,256.0,384.0)]
ports=[p['id'] for p in P['ports'] if (p.get('border') or {}).get('axis')=='x' and abs(float((p.get('border') or {}).get('value',-1))-384)<1e-9 and 256<=p['pos'][2]<=384]
legb=next(x for x in DJ['mid_levels']['border_audit']['legs'] if x['leg']=='B')
print(f'F3 legB edges={len(edges)} ports={len(ports)} proposal={legb.get("structure")} not_graph={all(legb.get("structure")!=e["id"] for e in S["edges"])}')
ng=nb=cc=cb=0
for p in P['ports']:
    for d in ('owner_to_neighbour','neighbour_to_owner'):
        l=(p.get('crossing_test') or {}).get(d)
        if l:
            ng+=1; run=float(l['run_m']); de=abs(float(l['exit_station_m'])-float(l['approach_station_m']))
            if run<=0 or abs(run-de)>1e-6: nb+=1
for n,j in DJ.items():
    for p in j.get('ports',[]):
        for d in ('owner_to_neighbour','neighbour_to_owner'):
            l=(p.get('crossing_test') or {}).get(d)
            if l:
                cc+=1; run=float(l['run_m']); de=abs(float(l['exit_station_m'])-float(l['approach_station_m']))
                if run<=0 or abs(run-de)>1e-6: cb+=1
print(f'F4 graph={ng} bad={nb}; copies={cc} bad={cb}')
fail4=bool(nb or cb)
print('FAILURES:',len(fails)+(0 if f1 else 1)+(0 if not fail4 else 1)+(0 if (not edges and not ports and legb.get('ports')==[]) else 1))
sys.exit(1 if fails or not f1 or fail4 or edges or ports else 0)
