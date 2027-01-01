import json,os,subprocess,threading,time,queue,tempfile,sys,re
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
root=os.getcwd(); gray=f'{root}/gray/target/debug/gray'; home=tempfile.mkdtemp(); work=tempfile.mkdtemp()
script=[]; seen=[]; ok=True
class H(BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        b=json.dumps({"data":[{"id":m,"name":m,"context_length":200000} for m in("test-model","other-model")]}).encode()
        s.send_response(200); s.send_header('content-type','application/json'); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_POST(s):
        r=json.loads(s.rfile.read(int(s.headers.get('content-length',0))) or '{}')
        names=[t.get('name') or t.get('function',{}).get('name') for t in r.get('tools') or []]; print('   POST',s.path,r.get('model'),names,len(r.get('messages') or []),flush=True)
        main='bash' in names
        if main: seen.append(r)
        step=script.pop(0) if main and script else "ok"
        if not isinstance(step,str) and step[0]=='self_control':
            import shlex; step=['bash',{'command':'kit self_control '+' '.join('--%s %s'%(k,shlex.quote(v)) for k,v in step[1].items())}]
        if isinstance(step,str): d=[{"content":step}]; fin="stop"
        else: d=[{"tool_calls":[{"index":0,"id":f"c{len(seen)}","type":"function","function":{"name":step[0],"arguments":json.dumps(step[1])}}]}]; fin="tool_calls"
        s.send_response(200); s.send_header('content-type','text/event-stream'); s.send_header('connection','close'); s.end_headers()
        for x in d: s.wfile.write(('data: '+json.dumps({"choices":[{"index":0,"delta":x}]})+'\n\n').encode())
        s.wfile.write(('data: '+json.dumps({"choices":[{"index":0,"delta":{},"finish_reason":fin}],"usage":{"prompt_tokens":5,"completion_tokens":2,"total_tokens":7}})+'\n\ndata: [DONE]\n\n').encode())
srv=ThreadingHTTPServer(('127.0.0.1',0),H); threading.Thread(target=srv.serve_forever,daemon=True).start()
base=f'http://127.0.0.1:{srv.server_address[1]}'
env={k:os.environ[k] for k in('PATH',)}; env.update(HOME=home,GRAY_HOME=home,GRAY_USER_HOME=home,GRAY_BIN=gray)
i=subprocess.run([gray,'plugin','install',f'{root}/essentials/plugin.sh'],env=env,cwd=work,input='y\ny\n',capture_output=True,text=True); print(i.stdout[-800:],i.stderr[-800:])
print(subprocess.run([gray,'plugin','capabilities','essentials','--all'],env=env,cwd=work,capture_output=True,text=True,input='y\n'))
print(subprocess.run([gray,'plugin','list'],env=env,cwd=work,capture_output=True,text=True).stdout)
p=subprocess.Popen([gray,'--stdio','--model','test-model','--base-url',base,'--api-key','k'],env=env,cwd=work,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=open('/tmp/err','w'),text=True,bufsize=1)
q=queue.Queue(); threading.Thread(target=lambda:[q.put(json.loads(l)) for l in p.stdout if l.strip().startswith('{')],daemon=True).start()
def send(v): p.stdin.write(json.dumps(v)+'\n')
asks=[]; deny=False
def settle(quiet=4):
    while True:
        try: v=q.get(timeout=quiet)
        except queue.Empty: return
        if v.get('type')=='ask':
            asks.append(v); qs=v['questions']; a={x['id']:[x['options'][-1 if deny and x['id']=='switch' else 0]['label']] for x in qs}; send({"id":900+len(asks),"type":"approve","ask_id":v['ask_id'],"answers":a})
        if v.get('type') in('say','turn_start','turn_end','ask','error','hello'): print('   ',json.dumps(v)[:330]) if v.get('type')!='ask' else None
def text(m):
    c=m.get('content'); return c if isinstance(c,str) else ' '.join(x.get('text','') for x in c or [])
def last(r): return [text(m) for m in r['messages'] if m['role']=='user'][-1]
def tools(r): return [text(m) for m in r['messages'] if m['role']=='tool']
def check(n,c,more=''):
    global ok; ok&=bool(c); print(('PASS ' if c else 'FAIL ')+n,more if not c else '')
def turn(name,prompt,steps):
    print('##',name); script[:]=steps; n=len(seen); send({"id":len(seen)+1000,"type":"prompt","text":prompt}); settle(); return seen[n:]
settle(6)
r=turn('model','use the other one',[["self_control",{"run":"help"}],["self_control",{"run":"model other-model","note":"carry on A"}],"switching","done A"])
if not r: print(open('/tmp/err').read()[-3000:]); sys.exit(1)
print(next((x for x in text(r[0]['messages'][0]).splitlines() if 'self_control' in x),'NOT IN PROMPT')); print(tools(r[1]))
check('help answers',r and 'run is one of' in tools(r[1])[0]); check('first part on the old model',r[0]['model']=='test-model'); check('carries on with the other model',len(r)==4 and r[3]['model']=='other-model',[x['model'] for x in r]); check('the note is its own',len(r)==4 and 'the user did not write it' in last(r[3]) and 'carry on A' in last(r[3]),last(r[-1]))
saved=open(home+'/config.json').read() if os.path.exists(home+'/config.json') else ''; check('the default stays','other-model' not in saved,saved[:300])
open(work+'/keep.txt','w').write('mine\n'); [subprocess.run(['git','-c','user.name=t','-c','user.email=t@t']+a,cwd=work) for a in(['init','-q'],['add','-A'],['commit','-qm','x'])]
r=turn('back','make the file',[["bash",{"command":"printf broken > made.txt; printf changed > keep.txt"}],["self_control",{"run":"back","note":"do it in Rust"}],"going back","done B"])
check('asks the same again with the note',len(r)==4 and last(r[3]).count('make the file')>=1 and 'do it in Rust' in last(r[3]),last(r[-1])); check('the failed try is gone',len(r)==4 and not any('printf broken' in json.dumps(m) for m in r[3]['messages'])); check('files are back',open(work+'/keep.txt').read()=='mine\n' and not os.path.exists(work+'/made.txt'),os.listdir(work))
r=turn('fresh','long talk',[["self_control",{"run":"fresh","note":"only this matters"}],"ok","done C"])
check('only the note is left',len(r)==3 and any('only this matters' in text(m) for m in r[2]['messages']) and 'long talk' not in json.dumps(r[2]['messages']),[last(r[-1]),len(r)])
n=len(asks); r=turn('guards','switch things',[["self_control",{"run":"off essentials"}],["self_control",{"run":"off essentials/permissions"}],["self_control",{"run":"off essentials/vim"}],"done D"])
t=tools(r[-1]); check('checks stay on',sum('only the user can switch it off' in x for x in t)==2,t); mine=[a for a in asks[n:] if 'switch' in json.dumps(a['questions']) and 'vim' in json.dumps(a['questions'])]; check('asked before vim went off',len(mine)>=1,asks[n:]); parts=json.load(open(home+'/plugins/parts.json')) if os.path.exists(home+'/plugins/parts.json') else {}; check('vim is off',parts.get('essentials',{}).get('vim') is False,parts)
deny=True; r=turn('no means no','again',[["self_control",{"run":"on essentials/vim"}],"done E"]); deny=False
parts=json.load(open(home+'/plugins/parts.json')); check('vim stays off after a no',parts['essentials'].get('vim') is False,parts)
r=turn('compact','sum up',[["self_control",{"run":"compact","note":"carry on F"}],"ok","done F"]); check('carries on after the summary','carry on F' in last(seen[-1]),last(seen[-1]))
print('##','stop'); script[:]=[["self_control",{"run":"model test-model","note":"must not happen"}],["bash",{"command":"sleep 25"}],"x"]; n=len(seen); send({"id":5000,"type":"prompt","text":"stop me"}); settle(3); print(tools(seen[-1])[-1:]); send({"id":5001,"type":"interrupt"}); settle(5); check('the change was waiting',len(seen)-n==2 and 'when your reply ends' in tools(seen[-1])[-1],len(seen)-n); check('a stop drops the change',not any('must not happen' in last(x) and 'Continuing' in last(x) for x in seen[n:]))
r=turn('limit','try hard',[x for k in range(4) for x in (["self_control",{"run":"back","note":f"again {k}"}],"ok")]); t=' '.join(y for x in r for y in tools(x)); check('going back has a limit','several times already' in t,t[-400:])
p.terminate(); print(open('/tmp/err').read()[-1500:]); sys.exit(0 if ok else 1)
