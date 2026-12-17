'use strict';
const $=s=>document.querySelector(s);
const names=['Fighters','Weapons','Stages','Objects','Effects','Images','Sounds','Music','Movies','Archive'];
const groups=new Map(names.map(name=>[name,[]]));
for(const item of catalog)groups.get(item[0]).push(item);
for(const k of ['Fighters','Weapons'])groups.get(k).sort((a,b)=>a[4]-b[4]);
let section,items,page,selected;
const perPage=48;
function statusLine(text){$('#status').textContent=text;}
function clear(){
  viewer.clear();
  $('#preview').hidden=true;
  for(const tag of ['video','audio']){
    const el=$(tag);
    if(el.hasAttribute('src')){el.pause();el.removeAttribute('src');el.load();}
    el.hidden=true;
  }
  $('#tools').hidden=true;
  $('#raw').hidden=true;
  $('h2').textContent=$('#tip').textContent=$('#subtitle').textContent='';
  statusLine('');
}
function show(i){
  clear();
  selected=i;
  for(const el of $('#list').children){
    const active=Number(el.dataset.id)===i;
    el.classList.toggle('active',active);el.setAttribute('aria-pressed',String(active));
  }
  if(!items.length){statusLine('No matching records.');return;}
  const [kind,title,meta,path,extra]=items[i];
  $('h2').textContent=title;
  $('#subtitle').textContent=meta;
  if(path.endsWith('.js')){
    $('#tools').hidden=false;
    $('#tip').textContent=kind==='Fighters'?'Drag to rotate. Bind pose measures the full model, including hair, footwear and armor.':kind==='Stages'?'Drag to orbit the stage. Scroll to zoom. Static geometry only.':'Drag to rotate. Scroll to zoom. The model is shown in its bind pose.';
    viewer.open(path,kind);
  }else{
    const raw=$('#raw');
    raw.hidden=false;raw.href=extra||path;raw.textContent=extra?'Save original ↓':'Save file ↓';
    const tag=path.endsWith('.png')?'#preview':path.endsWith('.wav')?'audio':path.endsWith('.mp4')?'video':null;
    if(tag){
      const el=$(tag);el.src=path;el.hidden=false;
      if(tag==='#preview')el.alt=title+' '+meta;
    }else statusLine(path.endsWith('.sfd')?'Original Sofdec movie. Run with --movies for an MP4 preview.':'Original disc record. Save a copy to inspect the binary data.');
  }
}
function list(start=0){
  page=start;const first=page*perPage;
  const root=$('#list');root.replaceChildren();
  $('#count').textContent=items.length.toLocaleString('en');
  $('#page').textContent=(page+1)+' / '+Math.max(1,Math.ceil(items.length/perPage));
  $('#prev').disabled=!page;$('#next').disabled=first+perPage>=items.length;
  items.slice(first,first+perPage).forEach(([,title,meta,path],j)=>{
    const button=document.createElement('button');
    button.dataset.id=first+j;button.onclick=()=>show(first+j);
    if(path.endsWith('.png')){
      const pic=document.createElement('img');pic.alt='';pic.loading='lazy';pic.src=path;button.append(pic);
    }
    const label=document.createElement('div');label.textContent=title;
    const sub=document.createElement('small');sub.textContent=meta;label.append(sub);button.append(label);root.append(button);
  });
  root.scrollTop=0;show(first);
}
function filter(){
  const words=$('input').value.toLowerCase().trim().split(/\s+/);
  items=groups.get(section).filter(([,title,meta])=>words.every(w=>(title+' '+meta).toLowerCase().includes(w)));
  list();
}
function switchTo(name){
  section=name;
  for(const b of $('nav').children){
    b.classList.toggle('active',b.textContent===name);b.setAttribute('aria-pressed',String(b.textContent===name));
  }
  $('input').value='';filter();
}
for(const [name,values] of groups){
  if(values.length){
    const button=document.createElement('button');button.textContent=name;
    button.onclick=()=>switchTo(name);$('nav').append(button);
  }
}
$('#prev').onclick=()=>list(page-1);
$('#next').onclick=()=>list(page+1);
$('input').oninput=filter;
$('#minus').onclick=()=>viewer.zoom(1.2);
$('#reset').onclick=viewer.reset;
$('#plus').onclick=()=>viewer.zoom(1/1.2);
$('#list').onkeydown=e=>{
  if(!['ArrowUp','ArrowDown'].includes(e.key))return;
  e.preventDefault();
  const id=Math.min(items.length-1,Math.max(0,selected+(e.key==='ArrowUp'?-1:1)));
  if(Math.floor(id/perPage)!==page)list(Math.floor(id/perPage));
  show(id);$('#list .active')?.focus();
};
switchTo('Fighters');
