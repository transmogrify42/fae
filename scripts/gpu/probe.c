// Looks at the screen of the viewer, as a person would.
//   probe video SECONDS    counts the frame numbers that arrive (blocks at the top left)
//   probe scroll SECONDS   counts how often the page moves
//   probe pictures COUNT   writes whole pictures of the video to standard output, each after its frame number
//   probe keys COUNT       times from pressing a key until the screen changes
//   probe clicks COUNT     the same for the mouse's button
//   probe moves COUNT      the same for moving the mouse across the middle
//   probe menus COUNT      the same for opening and closing a menu at the top left
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/extensions/XShm.h>
#include <X11/extensions/XTest.h>
#include <X11/keysym.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/shm.h>
#include <time.h>
#include <unistd.h>
#define BITS 12
static int BLOCK=48;
static Display *d; static XImage *im; static XShmSegmentInfo shm; static int X, Y, W, H;
static double now(void);
// How often and how long the picture stood still for more than 0.2 s, and in long tests how many frames came in each second.
static void freezes(double*t,int n,double start,double much){int k=0;double sum=0,last=start;for(int i=0;i<=n;i++){double at=i<n?t[i]:start+much;if(at-last>.2){k++;sum+=at-last;}last=at;}
 printf("freezes %d frozen_s %.1f",k,sum);if(much>=30){printf(" each_second");int i=0;for(int a=1;a<=much;a++){int c=0;while(i<n&&t[i]<start+a){i++;c++;}printf(" %d",c);}}printf("\n");}
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static void area(int x,int y,int w,int h){X=x;Y=y;W=w;H=h;int s=DefaultScreen(d);
 im=XShmCreateImage(d,DefaultVisual(d,s),DefaultDepth(d,s),ZPixmap,NULL,&shm,w,h);
 shm.shmid=shmget(IPC_PRIVATE,im->bytes_per_line*h,IPC_CREAT|0600);shm.shmaddr=im->data=shmat(shm.shmid,0,0);
 XShmAttach(d,&shm);XSync(d,0);shmctl(shm.shmid,IPC_RMID,0);}
// The page and the letters are in the middle of any screen.
static int wide(void){return DisplayWidth(d,DefaultScreen(d));}
static int high(void){return DisplayHeight(d,DefaultScreen(d));}
static void look(void){XShmGetImage(d,DefaultRootWindow(d),im,X,Y,AllPlanes);}
static int light(int x,int y){unsigned char*p=(unsigned char*)im->data+y*im->bytes_per_line+x*4;return (p[0]+p[1]+p[2])/3;}
#define CELLS 4096
static int cells(unsigned char*c){int n=0;for(int y=2;y<H;y+=H/64)for(int x=2;x<W&&n<CELLS;x+=W/64)c[n++]=light(x,y);return n;}
static double differ(unsigned char*a,unsigned char*b,int n){int k=0;for(int i=0;i<n;i++)if(abs(a[i]-b[i])>40)k++;return (double)k/n;}
static int by(const void*a,const void*b){double x=*(double*)a,y=*(double*)b;return x<y?-1:x>y;}
// What a person does: a key, a click, a movement or a menu.
static void act(const char*what,int i,int down){
 if(!strcmp(what,"clicks"))XTestFakeButtonEvent(d,1,down,0);
 else if(!strcmp(what,"moves")){if(down)XTestFakeMotionEvent(d,-1,wide()/2+(i%2?-150:150),high()/2+350,0);}
 else if(!strcmp(what,"menus")){KeyCode alt=XKeysymToKeycode(d,XK_Alt_L),f=XKeysymToKeycode(d,XK_f),out=XKeysymToKeycode(d,XK_Escape);
  if(i%2)XTestFakeKeyEvent(d,out,down,0);else if(down){XTestFakeKeyEvent(d,alt,1,0);XTestFakeKeyEvent(d,f,1,0);}else{XTestFakeKeyEvent(d,f,0,0);XTestFakeKeyEvent(d,alt,0,0);}}
 else XTestFakeKeyEvent(d,XKeysymToKeycode(d,XK_a),down,0);
 XFlush(d);}
int main(int c,char**v){if(getenv("SCALE"))BLOCK*=atoi(getenv("SCALE"));d=XOpenDisplay(0);if(!d||c<3)return 1;double much=atof(v[2]);static double t[100000];int n=0;
 if(!strcmp(v[1],"video")){area(0,0,BITS*BLOCK,BLOCK);int last=-1,shown=-1,back=0,samples=0;double s=now();
  while(now()-s<much){look();samples++;int code=0;for(int i=0;i<BITS;i++)if(light(i*BLOCK+BLOCK/2,BLOCK/2)>128)code|=1<<i;
   int g=code;for(int m=g>>1;m;m>>=1)g^=m;
   // Just before a new picture, a screen can show the one before the last again for a few milliseconds. That is no new one. If it is
   // far back, the film has started again.
   if(g!=shown){int late=last>=0?(last-g)&4095:0;if(late>0&&late<10)back++;else if(g!=last){last=g;t[n++]=now();}shown=g;}usleep(1500);}
  double gap=0;int h=0;for(int i=1;i<n;i++){double g=t[i]-t[i-1];h+=g>.025;if(g>gap)gap=g;}
  printf("fps %.1f hitches_per_s %.1f gap_ms %.0f back %d looks %.0f ",n/much,h/much,gap*1000,back,samples/much);freezes(t,n,s,much);
 }else if(!strcmp(v[1],"pictures")){area(0,0,1920,1080);
  for(int k=0;k<much;k++){usleep(700000);look();int code=0;for(int i=0;i<BITS;i++)if(light(i*BLOCK+BLOCK/2,BLOCK/2)>128)code|=1<<i;
   int g=code;for(int m=g>>1;m;m>>=1)g^=m;fwrite(&g,4,1,stdout);fwrite(im->data,1920*4,1080,stdout);}
 }else if(!strcmp(v[1],"watch")){area(wide()/2-560,high()/2-240,1100,480);static unsigned char a[CELLS],b[CELLS];look();int k=cells(a);double s=now();
  while(now()-s<much){look();cells(b);if(differ(a,b,k)>.3){printf("there %.2f\n",now()*1000);memcpy(a,b,k);}usleep(200);}
 }else if(!strcmp(v[1],"squeeze")){ // SECONDS FROM TO: how late frames are, against the first seconds
  double from=atof(v[3]),to=atof(v[4]);static double off[100000];int last=-1;area(0,0,BITS*BLOCK,BLOCK);double s=now();long turns=0;
  while(now()-s<much){look();int code=0;for(int i=0;i<BITS;i++)if(light(i*BLOCK+BLOCK/2,BLOCK/2)>128)code|=1<<i;
   int g=code;for(int m=g>>1;m;m>>=1)g^=m;
   if(g!=last){if(last>=0&&last-g>2048)turns++;last=g;t[n]=now()-s;off[n]=t[n]-(g+4096*turns)/60.0;n++;}usleep(1500);}
  static double a[100000];int k=0;for(int i=0;i<n;i++)if(t[i]<from)a[k++]=off[i];qsort(a,k,sizeof*a,by);double usual=k?a[k/2]:0;
  int in=0,frozen=0;double worst=0,sum=0,gap=0,back=-1,before=0;
  for(int i=0;i<n;i++){double late=off[i]-usual;if(t[i]<from)before++;if(t[i]>=from&&t[i]<to){in++;sum+=late;}if(t[i]>=from&&late>worst)worst=late;
   if(i&&t[i]>=from&&t[i]-t[i-1]>gap)gap=t[i]-t[i-1];if(t[i]>=to&&late>.1)back=t[i]-to;}
  printf("fps_before %.1f fps_during %.1f late_ms %.0f worst_ms %.0f longest_freeze_ms %.0f back_after_s %.1f\n",before/from,in/(to-from),in?sum/in*1000:-1,worst*1000,gap*1000,back<0?0:back);
 }else if(!strcmp(v[1],"scroll")){area(wide()/2-400,300,768,640);static unsigned char a[CELLS],b[CELLS];look();int k=cells(a),samples=0;double s=now();
  while(now()-s<much){look();samples++;cells(b);if(differ(a,b,k)>.03){memcpy(a,b,k);t[n++]=now();}usleep(1500);}
  double gap=0;for(int i=1;i<n;i++)if(t[i]-t[i-1]>gap)gap=t[i]-t[i-1];
  printf("fps %.1f gap_ms %.0f looks %.0f ",n/much,gap*1000,samples/much);freezes(t,n,s,much);
 }else{int menus=!strcmp(v[1],"menus");double enough=menus?.02:.3;if(menus)area(60,90,400,500);else area(wide()/2-560,high()/2-240,1100,480);static unsigned char a[CELLS],b[CELLS];int lost=0;srand(7);
  for(int i=0;i<much;i++){usleep(250000+rand()%150000);look();int k=cells(a);double s=now();act(v[1],i,1);
   int up=0;for(;;){look();cells(b);double e=now()-s;if(!up&&e>.03){act(v[1],i,0);up=1;}
    if(differ(a,b,k)>enough){if(!i)printf("first key %.0f ms, ",e*1000);if(c>3)printf("press %.2f seen %.2f\n",s*1000,now()*1000);t[n++]=e*1000;if(e>.045)printf("slow key %d: %.0f ms, ",i,e*1000);break;}if(e>2){lost++;break;}usleep(300);}
   if(!up){usleep(20000);act(v[1],i,0);}}
  qsort(t,n,sizeof*t,by);if(n){double m=0,q=0;for(int i=0;i<n;i++)m+=t[i]/n;for(int i=0;i<n;i++)q+=(t[i]-m)*(t[i]-m)/(n>1?n-1:1);printf("mean_ms %.1f sd %.1f median %.1f p10 %.1f p90 %.1f p99 %.1f lost %d of %d\n",m,sqrt(q),t[n/2],t[n/10],t[n*9/10],t[n*99/100],lost,(int)much);}else printf("delay_ms none lost %d\n",lost);}
 return 0;}
