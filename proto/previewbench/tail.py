"""Tail word error of each preview: its last words against the last WORDS words of the final pass."""
import collections, re, statistics, sys
WORDS = 6
norm = lambda s: re.sub(r"[^\w\s']", " ", s.lower()).split()
def tail_errors(ref, hyp):
    # Edit distance of the reference tail to the best suffix of the preview: words before it are free.
    r, h = ref[-WORDS:], hyp
    prev = [0] * (len(h) + 1)
    for i in range(1, len(r) + 1):
        cur = [i] + [0] * len(h)
        for j in range(1, len(h) + 1): cur[j] = min(prev[j] + 1, cur[j-1] + 1, prev[j-1] + (r[i-1] != h[j-1]))
        prev = cur
    return prev[-1], len(r)
rows = [l.rstrip("\n").split("\t") for l in open(sys.argv[1])]
final = {(r[5], r[1]): norm(r[4]) for r in rows if r[2] == "final"}
err, tot, ms, loops, lang = collections.Counter(), collections.Counter(), collections.defaultdict(list), collections.Counter(), collections.defaultdict(collections.Counter)
for r in rows:
    ms[r[2]].append(int(r[3]))
    ref = final.get((r[5], r[1]), [])
    if r[2] == "final" or len(ref) < 3: continue
    h = norm(r[4]); e, n = tail_errors(ref, h); e = min(e, n); err[r[2]] += e; tot[r[2]] += n; lang[r[2]][r[0]] += e; lang[r[2]][r[0] + "_n"] += n
    loops[r[2]] += len(h) > 8 * float(r[2].split(":")[0]) / 1.5 or (len(h) > 8 and len(set(h)) < len(h) / 3)
for c in ms:
    v = sorted(ms[c])
    print(f"{c:12} n={len(v):4} ms median {statistics.median(v):6.0f} p95 {v[int(len(v)*.95)]:6}" + (f"  tail WER {100*err[c]/tot[c]:5.1f} %  loops {loops[c]:3}  " + " ".join(f"{l} {100*lang[c][l]/max(1,lang[c][l+'_n']):.0f}" for l in ("es","en","ru")) if tot[c] else ""))
