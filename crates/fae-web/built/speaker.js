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
var r=class{#e=new Float32Array(2*48e3);#s=1;#t=1;#r=1;#E=-1;#a=!1;#c=!1;#o=1440;#i=1/0;#l=0;put(t,s){t===this.#E&&this.#c&&(this.#o=Math.min(this.#o*3/2,7200)),this.#E=t+1,this.#c=!1,this.#h>this.#o+5760&&(this.#n(this.#h-this.#o),this.#A()),this.#e.set(s,2*this.#s),this.#s+=s.length/2}take(t,s){if(!this.#a){if(this.#h<this.#o){t.fill(0),s.fill(0);return}this.#n(this.#h-this.#o),this.#a=!0}for(let i=0;i<t.length;i++){let e=this.#t+2<this.#s;t[i]=e?this.#u(0):0,s[i]=e?this.#u(1):0,this.#t+=e?this.#r:0}let o=this.#t+2>=this.#s;if(this.#n(0),o){this.#a=!1,this.#c=!0,this.#A();return}this.#i=Math.min(this.#i,this.#h),this.#l+=t.length,this.#l>=48e3&&(this.#F(),this.#A())}get#h(){return this.#s-Math.floor(this.#t)}#u(t){let s=Math.floor(this.#t),o=this.#t-s,i=this.#e,e=2*s+t,h=i[e];if(o===0)return h;let a=i[e-2],c=i[e+2],l=i[e+4];return h+o/2*(c-a+o*(2*a-5*h+4*c-l+o*(3*(h-c)+l-a)))}#n(t){this.#t+=t;let s=Math.floor(this.#t)-1;this.#e.copyWithin(0,2*s,2*this.#s),this.#s-=s,this.#t-=s}#F(){this.#i>6240&&this.#n(this.#i-480),this.#i>480+480/2?this.#r=1+.004:this.#i<480/2?this.#r=1-.004:(this.#r=1,this.#t=Math.round(this.#t))}#A(){this.#i=1/0,this.#l=0}};registerProcessor("speaker",class extends AudioWorkletProcessor{#e=new r;constructor(){super(),this.port.onmessage=({data:n})=>{n.onmessage=({data:t})=>this.#e.put(t.number,t.sound)}}process(n,[t]){return this.#e.take(t[0],t[1]),!0}});
