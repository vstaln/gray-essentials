import gzip, json, os, statistics, subprocess, sys, tempfile, time
def once(path, home, ask):
    env = dict(os.environ, HOME=home, GRAY_HOME=home + "/.gray")
    t = time.perf_counter()
    p = subprocess.Popen([path], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, cwd=home)
    at = []
    for i, m in enumerate(ask):
        p.stdin.write((json.dumps({"id": i + 1, "method": m, "params": {"session": {"id": "s", "cwd": home}}}) + "\n").encode()); p.stdin.flush()
        while True:
            line = p.stdout.readline()
            if not line: return at
            if json.loads(line).get("id") == i + 1: break
        at.append((time.perf_counter() - t) * 1000)
    rss = [l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmRSS")][0].split()[1]
    p.stdin.write(b'{"method":"plugin/shutdown","params":{}}\n'); p.stdin.close(); p.wait()
    return at + [int(rss) / 1024]
for path in map(os.path.abspath, sys.argv[1:]):
    data = open(path, "rb").read()
    print(f"{os.path.basename(path)}: {len(data)/1e6:.2f} MB, {len(gzip.compress(data, 9))/1e6:.2f} MB packed")
    home = tempfile.mkdtemp(); os.mkdir(home + "/.gray")
    for ask in (["plugin/manifest"], ["plugin/manifest", "plugin/tools", "prompt/context"]):
        runs = [once(path, home, ask) for _ in range(40)]
        runs = [r for r in runs if len(r) == len(ask) + 1]
        if runs: print("  ", ask, "ms:", [round(statistics.median(c), 1) for c in zip(*runs)], "(last is MB of memory)")
    m = [time.perf_counter() for _ in [0]]; subprocess.run([path, "manifest"], stdout=subprocess.DEVNULL); print("   manifest command ms:", round((time.perf_counter() - m[0]) * 1000, 1))
# 2
