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
var r=class{#h=new Float32Array(2*48e3);#e=1;#t=1;#r=1;#E=-1;#n=!1;#A=!1;#i=1440;#a=1/0;#s=1/0;#f=0;#c=0;put(t,s){if(t===this.#E&&this.#A?(this.#i=Math.min(this.#i*3/2,7200),this.#F()):t===this.#E&&(this.#s=Math.min(this.#s,this.#a)),this.#a=1/0,this.#E=t+1,this.#A=!1,this.#o>this.#i+5760&&(this.#l(this.#o-this.#i),this.#F()),this.#n&&this.#c>=480&&s.every(e=>Math.abs(e)<.001)){this.#c-=480;return}this.#h.set(s,2*this.#e),this.#e+=s.length/2}take(t,s){if(!this.#n){if(this.#o<this.#i){t.fill(0),s.fill(0);return}this.#l(this.#o-this.#i),this.#n=!0}for(let i=0;i<t.length;i++){let h=this.#t+2<this.#e;t[i]=h?this.#M(0):0,s[i]=h?this.#M(1):0,this.#t+=h?this.#r:0}let e=this.#t+2>=this.#e;if(this.#l(0),e){this.#n=!1,this.#A=!0;return}this.#a=Math.min(this.#a,this.#o),this.#f+=t.length,this.#f>=96e3&&this.#s<1/0&&(this.#T(),this.#F())}get#o(){return this.#e-Math.floor(this.#t)}#M(t){let s=Math.floor(this.#t),e=this.#t-s,i=this.#h,h=2*s+t,o=i[h];if(e===0)return o;let a=i[h-2],c=i[h+2],l=i[h+4];return o+e/2*(c-a+e*(2*a-5*o+4*c-l+e*(3*(o-c)+l-a)))}#l(t){this.#t+=t;let s=Math.floor(this.#t)-1;this.#h.copyWithin(0,2*s,2*this.#e),this.#e-=s,this.#t-=s}#T(){this.#s>6240&&this.#l(this.#s-480),this.#c=Math.max(0,this.#s-480),this.#i=Math.max(1440,this.#i-this.#c),this.#s>480+480/2?this.#r=1+.004:this.#s<480/2?this.#r=1-.004:(this.#r=1,this.#t=Math.round(this.#t))}#F(){this.#s=1/0,this.#f=0}};registerProcessor("speaker",class extends AudioWorkletProcessor{#h=new r;constructor(){super(),this.port.onmessage=({data:n})=>{n.onmessage=({data:t})=>this.#h.put(t.number,t.sound)}}process(n,[t]){return this.#h.take(t[0],t[1]),!0}});
