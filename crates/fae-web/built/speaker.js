/* Part of this is capnp-es:

MIT License

Copyright (c) 2024 Pooya Parsa <pooya@pi0.io>
Copyright (c) 2017 Julián Díaz (jdiaz5513)

Based on https://github.com/jdiaz5513/capnp-ts/

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
*/
var n=class{#i=new Float32Array(2*48e3);#s=1;#t=1;#h=1;#A=-1;#n=!1;#E=!1;#o=1440;#a=1/0;#e=1/0;#f=0;#l=0;put(t,s){if(t===this.#A&&this.#E?(this.#o=Math.min(this.#o*3/2,7200),this.#u()):t===this.#A&&(this.#e=Math.min(this.#e,this.#a)),this.#a=1/0,this.#A=t+1,this.#E=!1,this.#r>this.#o+5760&&(this.#c(this.#r-this.#o),this.#u()),this.#n&&this.#l>=480&&s.every(e=>Math.abs(e)<.001)){this.#l-=480;return}this.#i.set(s,2*this.#s),this.#s+=s.length/2}take(t,s){if(!this.#n){if(this.#r<this.#o){t.fill(0),s.fill(0);return}this.#c(this.#r-this.#o),this.#n=!0}for(let i=0;i<t.length;i++){let o=this.#t+2<this.#s;t[i]=o?this.#F(0):0,s[i]=o?this.#F(1):0,this.#t+=o?this.#h:0}let e=this.#t+2>=this.#s;if(this.#c(0),e){this.#n=!1,this.#E=!0;return}this.#a=Math.min(this.#a,this.#r),this.#f+=t.length,this.#f>=96e3&&this.#e<1/0&&(this.#M(),this.#u())}get#r(){return this.#s-Math.floor(this.#t)}#F(t){let s=Math.floor(this.#t),e=this.#t-s,i=this.#i,o=2*s+t,h=i[o];if(e===0)return h;let a=i[o-2],l=i[o+2],A=i[o+4];return h+e/2*(l-a+e*(2*a-5*h+4*l-A+e*(3*(h-l)+A-a)))}#c(t){this.#t+=t;let s=Math.floor(this.#t)-1;this.#i.copyWithin(0,2*s,2*this.#s),this.#s-=s,this.#t-=s}#M(){this.#e>6240&&this.#c(this.#e-480),this.#l=Math.max(0,this.#e-480),this.#o=Math.max(1440,this.#o-this.#l),this.#e>480+480/2?this.#h=1+.004:this.#e<480/2?this.#h=1-.004:(this.#h=1,this.#t=Math.round(this.#t))}#u(){this.#e=1/0,this.#f=0}};registerProcessor("speaker",class extends AudioWorkletProcessor{#i=new n;constructor(){super(),this.port.onmessage=({data:r})=>{r.onmessage=({data:t})=>this.#i.put(t.number,t.sound)}}process(r,[t]){return this.#i.take(t[0],t[1]),!0}});registerProcessor("recorder",class extends AudioWorkletProcessor{#i;#s=new Float32Array(480);#t=0;constructor(){super(),this.port.onmessage=({data:r})=>this.#i=r}process([r]){for(let t of r?.[0]??[])this.#s[this.#t++]=t,this.#t===480&&(this.#i?.postMessage(this.#s,[this.#s.buffer]),this.#s=new Float32Array(480),this.#t=0);return!0}});
