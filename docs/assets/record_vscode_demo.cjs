// Records the README clips of the VS Code panel. MODE=A: hero loop (whole project, Export, three files,
// prompt). MODE=B: captioned walkthrough (pick files, Export, manifest, prompt).
// Setup: a clean `git archive` copy of the repo, VS Code started with --remote-debugging-port=9333 and a
// short --user-data-dir / --extensions-dir holding only the built VSIX. Then:
//   MODE=A OUT=takeA node docs/assets/record_vscode_demo.cjs && sh docs/assets/encode_demo.sh takeA 15
// DRY=1 runs the flow without capturing. Needs playwright-core (PLAYWRIGHT_MODULE to point at it).
const fs=require('fs'),path=require('path');
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright-core');
const MODE=process.env.MODE||'A',DRY=process.env.DRY==='1',OUT=process.env.OUT||('take'+MODE);
(async()=>{const b=await chromium.connectOverCDP('http://127.0.0.1:'+(process.env.CDP_PORT||9333)+'');const p=b.contexts()[0].pages()[0];
const wait=ms=>p.waitForTimeout(ms);const log=[];const t0=Date.now();const mark=s=>{log.push([(Date.now()-t0)/1000,s]);console.log(((Date.now()-t0)/1000).toFixed(1),s)};
await p.evaluate(()=>{for(const id of['demo-cursor','demo-cap','demo-style'])document.getElementById(id)?.remove();
 const st=document.createElement('style');st.id='demo-style';st.textContent='.notifications-toasts{display:none!important}';document.head.appendChild(st);
 const c=document.createElement('div');c.id='demo-cursor';Object.assign(c.style,{position:'fixed',left:'700px',top:'420px',width:'22px',height:'22px',borderRadius:'50%',background:'rgba(255,215,0,.6)',border:'2px solid #fff',zIndex:2147483647,pointerEvents:'none',transform:'translate(-50%,-50%)',transition:'left .8s ease-in-out, top .8s ease-in-out'});document.body.appendChild(c);
 const k=document.createElement('div');k.id='demo-cap';Object.assign(k.style,{position:'fixed',left:'50%',bottom:'34px',transform:'translateX(-50%)',padding:'10px 20px',borderRadius:'10px',background:'rgba(0,0,0,.82)',color:'#fff',font:'600 20px -apple-system,system-ui,sans-serif',zIndex:2147483646,pointerEvents:'none',opacity:0,transition:'opacity .35s',whiteSpace:'nowrap',border:'1px solid rgba(255,255,255,.15)'});document.body.appendChild(k);});
const cap=async s=>{mark('cap '+s);await p.evaluate(s=>{const k=document.getElementById('demo-cap');if(!s){k.style.opacity=0;return}k.textContent=s;k.style.opacity=1},s)};
const move=async loc=>{const bb=await loc.boundingBox();await p.evaluate(([x,y])=>{const c=document.getElementById('demo-cursor');c.style.left=x+'px';c.style.top=y+'px'},[bb.x+Math.min(bb.width/2,60),bb.y+bb.height/2]);await wait(950)};
const click=async loc=>{await move(loc);await p.evaluate(()=>document.getElementById('demo-cursor').animate([{transform:'translate(-50%,-50%) scale(1)'},{transform:'translate(-50%,-50%) scale(.55)'},{transform:'translate(-50%,-50%) scale(1)'}],{duration:320}));await loc.click();};
const sel=async t=>(await t.getAttribute('aria-selected'))==='true'&&await p.locator('.sidebar').isVisible();
const panel=async()=>{const t=p.getByRole('tab',{name:'Build AI Context'});if(!await sel(t))await t.click();await wait(1500);return p.frames().find(x=>x.parentFrame()&&x.parentFrame()!==p.mainFrame())};
// reset state: close editors, open panel, clear filters
await p.keyboard.press('Meta+K');await p.keyboard.press('Meta+W');
let f=await panel();
if(await f.getByText('Clear filters').isVisible().catch(()=>false)){await f.getByText('Clear filters').click();await wait(800)}
const s=f.getByRole('searchbox',{name:'Search files'});
for(let i=0;i<5;i++){await s.click();await s.press('End');for(const c of (await s.inputValue()))await s.press('Backspace');await s.pressSequentially('x');await wait(600);await s.press('Backspace');
 await f.getByRole('combobox',{name:'File format'}).selectOption({label:'All formats'});await wait(1500);
 const st=await f.getByRole('status').first().textContent();const m=st.match(/^(\d+) results · (\d+) selected/);
 if(m&&m[1]===m[2]&&+m[1]>150&&!(await s.inputValue())){console.log('reset ok',st);break}
 if(i===4)throw new Error('reset failed: '+st)}
await wait(800);
let stop=async()=>0;
if(!DRY){const dir=OUT;fs.rmSync(dir,{recursive:true,force:true});fs.mkdirSync(dir+'/frames',{recursive:true});const cdp=await p.context().newCDPSession(p),idx=[];let n=0;
 cdp.on('Page.screencastFrame',({data,sessionId})=>{const nm=`frames/${String(++n).padStart(6,'0')}.jpg`;fs.writeFileSync(path.join(dir,nm),Buffer.from(data,'base64'));idx.push([nm,Date.now()/1000]);cdp.send('Page.screencastFrameAck',{sessionId}).catch(()=>{})});
 await cdp.send('Page.startScreencast',{format:'jpeg',quality:92,everyNthFrame:1});
 stop=async()=>{await cdp.send('Page.stopScreencast');idx.push(['end',Date.now()/1000]);fs.writeFileSync(dir+'/frames.json',JSON.stringify(idx));fs.writeFileSync(dir+'/cues.json',JSON.stringify(log));return n}}
const exportAndShow=async(final)=>{
 const ex=f.getByRole('button',{name:/^Export \d+ files/});await click(ex);mark('export clicked '+(await ex.textContent()));
 await f.getByRole('button',{name:'Open prompt'}).waitFor({timeout:30000});await wait(1200);
 await cap('Three attachments: payload, manifest and prompt');
 {const t=p.getByRole('tab',{name:/^Explorer/});if(await sel(t))await move(t);else await click(t);}await wait(700);
 const gen=p.getByRole('treeitem',{name:'.gen_files'});await click(gen);await wait(700);
 const exp=p.getByRole('treeitem',{name:/^exported_sources_/}).first();await click(exp);await wait(2600);
 await final()};
if(MODE==='A'){
 await wait(600);await cap('Your whole project, ready for any AI chat');await wait(2400);
 await exportAndShow(async()=>{await click(p.getByRole('treeitem',{name:'baic_prompt.md'}));await cap('Attach the three files and ask your question');await wait(3500);});
}else{
 await cap('Build AI Context in VS Code: no Python needed');await wait(2600);
 await cap('Pick files by name or path');await click(s);await s.pressSequentially('src',{delay:170});await wait(1400);
 await cap('…and by file format');const fm=f.getByRole('combobox',{name:'File format'});await click(fm);await fm.selectOption('.py');await wait(2200);
 await cap('Tick or untick anything in the tree');const cb=f.getByRole('checkbox',{name:'cli_ui.py'});await click(cb);await wait(1400);await cb.click();await wait(1000);
 await cap('One click to export');await exportAndShow(async()=>{
  await cap('The manifest lists every file with its path and checksum');await click(p.getByRole('treeitem',{name:/_manifest_.*\.json$/}));await wait(4200);
  await cap('The prompt tells the AI how to unpack and verify');await click(p.getByRole('treeitem',{name:'baic_prompt.md'}));await wait(4000);
  await cap('Attach the three files to ChatGPT, Claude or Gemini');await wait(3200);});
}
await cap('');await wait(400);const n=await stop();mark('done frames='+n);
if(DRY)fs.writeFileSync(OUT+'.dry.json',JSON.stringify(log));process.exit(0)})().catch(e=>{console.error(e.message.split('\n')[0]);process.exit(1)});
