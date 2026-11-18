import json, sys, collections
trials = []
for f in sys.argv[1:]:
    trials += json.load(open(f))
by = collections.defaultdict(list)
for t in trials:
    by[t['scenario']].append(t)
loads = [float(t['load'].split()[0]) for t in trials if 'load' in t]
print('trials', len(trials), 'errors', sum(1 for t in trials if t.get('error')), 'load 1-min %.0f to %.0f' % (min(loads), max(loads)))
for s, ts in by.items():
    ok = [t for t in ts if not t.get('error')]
    lm = [t['last_moved_ms'] for t in ok]
    goal = sum(1 for t in ok if t['reached_goal'])
    errs = [t['error'][:80] for t in ts if t.get('error')]
    first_stop = []
    for t in ok:
        st = [e['at_ms'] for e in t['arm_events'] if e['what'] == 'stop called' and e['at_ms'] > -50]
        first_stop.append(round(st[0]) if st else None)
    print('%-30s n=%d  last moved after action: %s ms  reached goal %d/%d  first Stop on arm: %s %s' % (
        s, len(ok), ', '.join('%.0f' % x for x in lm), goal, len(ok), first_stop, errs))
