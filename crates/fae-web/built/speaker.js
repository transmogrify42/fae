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
var n=class{#i=new Float32Array(2*48e3);#s=1;#t=1;#h=1;#A=-1;#n=!1;#f=!1;#o=1440;#a=1/0;#e=1/0;#E=0;#l=0;put(s,t){if(s===this.#A&&this.#f?(this.#o=Math.min(this.#o*3/2,7200),this.#F()):s===this.#A&&(this.#e=Math.min(this.#e,this.#a)),this.#a=1/0,this.#A=s+1,this.#f=!1,this.#r>this.#o+5760&&(this.#c(this.#r-this.#o),this.#F()),this.#n&&this.#l>=480&&t.every(o=>Math.abs(o)<.001)){this.#l-=480;return}this.#i.set(t,2*this.#s),this.#s+=t.length/2}take(s,t){if(!this.#n){if(this.#r<this.#o){s.fill(0),t.fill(0);return}this.#c(this.#r-this.#o),this.#n=!0}for(let e=0;e<s.length;e++){let i=this.#t+2<this.#s;s[e]=i?this.#d(0):0,t[e]=i?this.#d(1):0,this.#t+=i?this.#h:0}let o=this.#t+2>=this.#s;if(this.#c(0),o){this.#n=!1,this.#f=!0;return}this.#a=Math.min(this.#a,this.#r),this.#E+=s.length,this.#E>=96e3&&this.#e<1/0&&(this.#M(),this.#F())}get#r(){return this.#s-Math.floor(this.#t)}#d(s){let t=Math.floor(this.#t),o=this.#t-t,e=this.#i,i=2*t+s,h=e[i];if(o===0)return h;let a=e[i-2],l=e[i+2],A=e[i+4];return h+o/2*(l-a+o*(2*a-5*h+4*l-A+o*(3*(h-l)+A-a)))}#c(s){this.#t+=s;let t=Math.floor(this.#t)-1;this.#i.copyWithin(0,2*t,2*this.#s),this.#s-=t,this.#t-=t}#M(){this.#e>6240&&this.#c(this.#e-480),this.#l=Math.max(0,this.#e-480),this.#o=Math.max(1440,this.#o-this.#l),this.#e>480+480/2?this.#h=1+.004:this.#e<480/2?this.#h=1-.004:(this.#h=1,this.#t=Math.round(this.#t))}#F(){this.#e=1/0,this.#E=0}};registerProcessor("speaker",class extends AudioWorkletProcessor{#i=new Map;#s=new Float32Array;#t=new Float32Array;constructor(){super(),this.port.onmessage=({data:r})=>{r.onmessage=({data:{lane:s,number:t,sound:o}})=>{let e=this.#i.get(s)??new n;this.#i.set(s,e),e.put(t,o)}}}process(r,[s]){let[t,o]=[s[0],s[1]];this.#s.length!==t.length&&(this.#s=new Float32Array(t.length),this.#t=new Float32Array(t.length));for(let e of this.#i.values()){e.take(this.#s,this.#t);for(let i=0;i<t.length;i++)t[i]+=this.#s[i],o[i]+=this.#t[i]}return!0}});registerProcessor("recorder",class extends AudioWorkletProcessor{#i;#s=new Float32Array(480);#t=0;constructor(){super(),this.port.onmessage=({data:r})=>this.#i=r}process([r]){for(let s of r?.[0]??[])this.#s[this.#t++]=s,this.#t===480&&(this.#i?.postMessage(this.#s,[this.#s.buffer]),this.#s=new Float32Array(480),this.#t=0);return!0}});
