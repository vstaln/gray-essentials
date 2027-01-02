import json,os,subprocess,threading,time,queue,tempfile,sys,re
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
root=os.getcwd(); gray=f'{root}/gray/target/debug/gray'; home=tempfile.mkdtemp(); work=tempfile.mkdtemp()
script=[]; seen=[]; got=[]; ok=True
class H(BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        if s.path.startswith('/echo'):
            got.append({k.lower():v for k,v in s.headers.items()}); b=json.dumps(got[-1]).encode(); s.send_response(200); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b); return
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
env={k:os.environ[k] for k in('PATH',)}; bind=tempfile.mkdtemp(); env['PATH']=bind+':'+env['PATH']; env['ENV_TOKEN']='env-key-5555555'; vault=tempfile.mkdtemp(); open(bind+'/secret-tool','w').write('#!/bin/sh\nfor n; do :; done\ncase $1 in store) cat > '+vault+'/$n;; lookup) cat '+vault+'/$n;; clear) rm '+vault+'/$n;; esac\n'); os.chmod(bind+'/secret-tool',0o755); os.symlink(gray,bind+'/gray'); env.update(HOME=home,GRAY_HOME=home,GRAY_USER_HOME=home,GRAY_BIN=gray)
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
    print('##',name); script[:]=steps; n=len(seen); send({"id":len(seen)+1000,**({"type":"command","line":prompt} if prompt[0]=="/" else {"type":"prompt","text":prompt})}); settle(); return seen[n:]
settle(6)

port=srv.server_address[1]
def sh(*a,inp=None): x=subprocess.run([gray,*a],env=env,cwd=work,capture_output=True,text=True,input=inp); return x.stdout+x.stderr
def bash(c): return ['bash',{'command':c}]
r=turn('guide','hello',[bash('kit create --run guide'),'done'])
if not r: print(open('/tmp/err').read()[-3000:]); sys.exit(1)
line=next((l for m in r[0]['messages'] for l in text(m).splitlines() if l.startswith('- create')),None); print(line)
check('the AI is told it can',line); check('guide answers','kit create --run' in tools(r[1])[-1],tools(r[1])[-1])
D=home+'/plugins-dev/gray-word-count'
edit=f"python3 - <<'X'\np='{D}/main.py'; s=open(p).read(); s=s.replace('return \"you said \" + args.get(\"text\", \"\")','return str(len(args[\"text\"].split())) + \" words\"'); open(p,'w').write(s)\nX"
r=turn('create','/create count the words in a text',[bash('kit create --run "new word-count" --about "Count the \\"words\\" in a text"'),bash('kit create --run "check word-count"'),bash(f'gray plugin install {D}/plugin.sh'),bash('kit word_count --text "a b c"'),bash(edit),bash('kit word_count --text "a b c"'),bash('gray cmd run word-count hi there'),bash('kit create --run "new word-count"'),bash('kit create --run "new Bad/name"'),bash('kit create --run "check nothing-here"'),'made it'])
check('/create starts it',r and 'count the words in a text' in last(r[0]) and 'kit create --run' in last(r[0]),last(r[0])[:300] if r else '')
t=tools(r[-1])[-10:]; [print('  >',x[:400].replace('\n',' | ')) for x in t]
check('made','/main.py has the tool word_count' in t[0]); check('checked','It works as a plugin' in t[1]); check('installed in the same chat','you said a b c' in t[3]); check('an edit works at once','3 words' in t[5]); check('its command works','you said hi there' in t[6]); check('no second one','already there' in t[7]); check('bad names refused',"can't be a plugin's name" in t[8]); check('nothing to check is an error','could not start' in t[9])
open(D+'/main.py','a').write(''); bad=home+'/plugins-dev/gray-loud'; os.makedirs(bad); open(bad+'/plugin.sh','w').write('#!/bin/sh\n[ "$1" = manifest ] && { echo \'{"name":"loud","version":"1","protocol":"1.0"}\'; exit; }\necho hello\ncat >/dev/null\n'); os.chmod(bad+'/plugin.sh',0o755)
r=turn('bad plugin','check it',[bash('kit create --run "check loud"'),'x']); check('a noisy plugin fails','stdout is only for replies' in tools(r[-1])[-1],tools(r[-1])[-1])
OLD='literal-key-77777'; os.makedirs(home+'/latchkey',exist_ok=True); json.dump({"hosts":{"unused.test":{"key":"other-key-88888"},f"127.0.0.1:{port}":{"header":"Authorization","prefix":"Bearer ","key":OLD}}},open(home+'/latchkey/config.json','w'))
U=f'http://127.0.0.1:{port}/echo'; L=f'http://localhost:{port}/echo'
def call(name,c): got.clear(); n=len(seen); r=turn(name,'call it',[bash(c),'ok']); out=tools(r[-1])[-1]; print('  >',out[:500].replace('\n',' | ')); return list(got),out,json.dumps(seen[n:])
g,o,a=call('old config',f'curl -sv {U}'); check('the key goes along',g and g[0].get('authorization')=='Bearer '+OLD,g); check('never shown',OLD not in a and '<secret:127.0.0.1' in o,o[:300])
g,o,a=call('nested',f'echo "got $(curl -s {U})"; x=1 curl -s "{U}?a=$HOME"'); check('inside quotes too',len(g)==2 and all(x.get('authorization')=='Bearer '+OLD for x in g),g); check('still hidden',OLD not in a)
g,o,a=call('other host',f'curl -s {L}; curl -s {U} {L}; curl -s -x {L} {U}; echo curl {U}'); check('no other host gets it',g and not any('authorization' in x for x in g),g); check('nothing leaks',OLD not in a and 'GRAY_HOST_KEY' not in o,o[:300])
g,o,a=call('old file read',f'cat {home}/latchkey/config.json'); check('the file is masked',OLD not in a,o)
print(sh('secrets','set','TOK',inp='stored-key-99999')); print(sh('secrets','host',f'localhost:{port}','TOK','--header','X-Api-Key: ')); print(sh('secrets','host','env.test','--env','ENV_TOKEN')); lst=sh('secrets','list'); print(lst); check('listed',all(x in lst for x in('TOK',f'127.0.0.1:{port}','$ENV_TOKEN')) and OLD not in lst); check('copied over',os.path.exists(home+'/secrets/hosts.json') and oct(os.stat(home+'/secrets/hosts.json').st_mode)[-3:]=='600')
g,o,a=call('stored secret',f'curl -s {L}; curl -s {U}'); check('each host gets its own',len(g)==2 and g[0].get('x-api-key')=='stored-key-99999' and 'authorization' not in g[0] and g[1].get('authorization')=='Bearer '+OLD and 'x-api-key' not in g[1],g); check('both hidden','stored-key' not in a and OLD not in a)
g,o,a=call('redirect flag',f'curl -sL {L}'); check('other headers stay out of redirects',g and 'x-api-key' not in g[0],g)
g,o,a=call('placeholder',"curl -s -H 'X-Mine: {{secret:TOK}}' "+U); check('placeholders still work',g and g[0].get('x-mine')=='stored-key-99999' and g[0].get('authorization')=='Bearer '+OLD,g)
print(sh('secrets','host',f'localhost:{port}','--off')); g,o,a=call('off',f'curl -s {L}'); check('off means off',g and 'x-api-key' not in g[0],g)
p2=home+'/plugins/lock.json'; l=json.load(open(p2)); l['plugins']['latchkey']=dict(l['plugins']['word-count'],argv=[],cli_argv=None,enabled=True); json.dump(l,open(p2,'w')); g,o,a=call('old plugin on',f'curl -s {U}'); check('waits while Latchkey is on',g and 'authorization' not in g[0],g)
p.terminate(); print(open('/tmp/err').read()[-1500:]); sys.exit(0 if ok else 1)
