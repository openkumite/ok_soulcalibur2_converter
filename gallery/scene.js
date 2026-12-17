'use strict';
// The scene script and PNG payloads load locally, including under file://.
// Reuse a single context and delete GPU resources on every item change.
const viewer = (() => {
  const canvas = document.querySelector('canvas');
  let gl, program, mesh, source, pose, drag, raf;
  function compile(type, code) {
    const shader=gl.createShader(type);
    gl.shaderSource(shader,code);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader,gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
    gl.attachShader(program,shader);
    gl.deleteShader(shader);
  }
  function init() {
    if (gl) return;
    gl=canvas.getContext('webgl2',{alpha:true,antialias:true});
    if (!gl) throw Error('This preview needs WebGL 2.');
    program=gl.createProgram();
    compile(gl.VERTEX_SHADER,'#version 300 es\n'+[
      'precision highp float;',
      'layout(location=0) in vec3 pos; layout(location=1) in vec3 normal;',
      'layout(location=2) in vec2 uv; layout(location=3) in vec4 color;',
      'uniform mat3 basis; uniform vec3 center; uniform vec4 lens; uniform float shaded;',
      'out vec2 tex; out vec4 tint;',
      'void main(){',
      ' vec3 p=(pos-center)*basis; float w=lens.x-p.z;',
      ' gl_Position=vec4(p.x*lens.y,p.y*lens.z,w-0.04,w);',
      ' tex=uv;',
      ' float light=clamp(0.76+0.54*dot(normal,vec3(0.60,0.72,0.35)),0.64,1.24);',
      ' tint=vec4(color.rgb*mix(1.,light,shaded),color.a);',
      '}'
    ].join('\n'));
    compile(gl.FRAGMENT_SHADER,'#version 300 es\n'+[
      'precision highp float; uniform float glossy; uniform sampler2D img; in vec2 tex; in vec4 tint; out vec4 result;',
      'void main(){result=texture(img,tex)*tint;if(glossy>0.5) result.a=1.;if(result.a<0.09) discard;}'
    ].join('\n'));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program,gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
    gl.useProgram(program);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA,gl.ONE_MINUS_SRC_ALPHA,gl.ONE,gl.ONE_MINUS_SRC_ALPHA);
  }
  const bytes=s=>Uint8Array.from(atob(s),c=>c.charCodeAt(0));
  const uniform=n=>gl.getUniformLocation(program,n);
  function render(){
    raf=0;
    if(!mesh||canvas.hidden)return;
    const d=Math.min(2,devicePixelRatio);
    const w=Math.max(1,Math.round(canvas.clientWidth*d)), h=Math.max(1,Math.round(canvas.clientHeight*d));
    if(canvas.width!==w||canvas.height!==h){canvas.width=w;canvas.height=h;}
    gl.viewport(0,0,w,h);
    gl.clear(gl.COLOR_BUFFER_BIT|gl.DEPTH_BUFFER_BIT);
    const {yaw,pitch,distance,focus}=pose;
    const c=Math.cos(yaw),s=Math.sin(yaw),u=Math.cos(pitch),v=Math.sin(pitch);
    gl.uniformMatrix3fv(uniform('basis'),false,[-s,0,c,-v*c,u,-v*s,-c*u,-v,-s*u]);
    gl.uniform3fv(uniform('center'),focus);
    const f=mesh.stage?1.63:2.8;
    gl.uniform4f(uniform('lens'),distance,f*h/w,f,0);
    gl.uniform1f(uniform('shaded'),mesh.stage?0:1);
    for(const {tex,idx,n,material} of mesh.parts){
      gl.uniform1f(uniform('glossy'),material===7?1:0);
      gl.bindTexture(gl.TEXTURE_2D,tex);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,idx);
      gl.drawElements(gl.TRIANGLES,n,gl.UNSIGNED_INT,0);
    }
  }
  function draw(){if(!raf)raf=requestAnimationFrame(render);}
  function reset(){
    if(!mesh)return;
    pose={yaw:mesh.stage?0.65:source.dataset.kind==='Weapons'?1.25:0.3,pitch:mesh.stage?0.15:0.06,distance:mesh.stage?6:mesh.size*1.52,focus:mesh.center.slice()};
    draw();
  }
  function clear(){
    source?.remove();source=null;
    if(mesh){
      for(const p of mesh.parts){gl.deleteTexture(p.tex);gl.deleteBuffer(p.idx);}
      gl.deleteBuffer(mesh.vertex);mesh=null;
    }
    canvas.hidden=true;
  }
  async function load(script,data){
    if(script!==source)return;
    try{
      const vertices=new Float32Array(bytes(data.vertices).buffer);
      const min=[Infinity,Infinity,Infinity],max=min.map(x=>-x);
      for(let i=0;i<vertices.length;i+=12)for(let j=0;j<3;j++){
        min[j]=Math.min(min[j],vertices[i+j]);max[j]=Math.max(max[j],vertices[i+j]);
      }
      const stage=source.dataset.kind==='Stages';
      const pics=await Promise.all(data.groups.map(async ([,png])=>{
        if(!png)return null;
        const image=new Image();image.src='data:image/png;base64,'+png;
        await image.decode();return image;
      }));
      if(script!==source)return;
      init();
      mesh={stage,parts:[],vertex:gl.createBuffer(),center:stage?[0,1,0]:max.map((x,i)=>(x+min[i])/2),size:Math.max(...max.map((x,i)=>x-min[i]))};
      gl.bindBuffer(gl.ARRAY_BUFFER,mesh.vertex);
      gl.bufferData(gl.ARRAY_BUFFER,vertices,gl.STATIC_DRAW);
      [3,3,2,4].forEach((size,i)=>{
        gl.enableVertexAttribArray(i);
        gl.vertexAttribPointer(i,size,gl.FLOAT,false,48,[0,12,24,32][i]);
      });
      data.groups.forEach(([indices,,material,opaque],i)=>{
        const tex=gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D,tex);
        if(pics[i])gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,gl.RGBA,gl.UNSIGNED_BYTE,pics[i]);
        else gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,1,1,0,gl.RGBA,gl.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]));
        gl.generateMipmap(gl.TEXTURE_2D);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.LINEAR_MIPMAP_LINEAR);
        const idx=gl.createBuffer(),raw=bytes(indices);
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,idx);
        gl.bufferData(gl.ELEMENT_ARRAY_BUFFER,raw,gl.STATIC_DRAW);
        mesh.parts.push({idx,tex,material:opaque?7:material,n:raw.length/4});
      });
      canvas.hidden=false;reset();statusLine('');
    }catch(error){if(script===source)statusLine(error.message);}
  }
  function open(path,kind){
    clear();statusLine('Loading geometry…');
    source=document.createElement('script');source.src=path;source.dataset.kind=kind;
    source.onerror=()=>statusLine('Missing model file.');
    document.head.append(source);
  }
  function zoom(mult){if(mesh){pose.distance=Math.min(250,Math.max(0.08,pose.distance*mult));draw();}}
  canvas.onpointerdown=e=>{canvas.setPointerCapture(e.pointerId);drag=e;};
  canvas.onlostpointercapture=()=>drag=null;
  canvas.onpointermove=e=>{
    if(!drag||!mesh)return;
    pose.yaw-=(e.clientX-drag.clientX)*0.009;
    pose.pitch=Math.max(-1.5,Math.min(1.5,pose.pitch+(e.clientY-drag.clientY)*0.009));
    drag=e;draw();
  };
  canvas.onwheel=e=>{e.preventDefault();zoom(Math.exp(e.deltaY*0.001));};
  canvas.onkeydown=e=>{
    if(!mesh)return;
    if(e.key==='ArrowLeft')pose.yaw-=0.1;
    else if(e.key==='ArrowRight')pose.yaw+=0.1;
    else if(e.key==='ArrowUp')zoom(0.9);
    else if(e.key==='ArrowDown')zoom(1.1);
    else return;
    e.preventDefault();draw();
  };
  new ResizeObserver(draw).observe(canvas);
  return {open,clear,load,reset,zoom};
})();
function loadScene(script,data){viewer.load(script,data);}
