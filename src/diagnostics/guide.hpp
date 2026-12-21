#pragma once
// Shared by the live dashboard and its offline rendering tests.
namespace guide {
using Clock=std::chrono::steady_clock;
using Time=Clock::time_point;
struct Progress {
 bool busy=false, preparing=false, saving=false;
 int tenth=0;
 double fraction=0;
};
inline Progress progress(Time now,Time at,bool busy,bool prepare,double preparation=2000.){
 if(!busy)return {};
 const double ms=std::chrono::duration<double,std::milli>(now-at).count();
 const double left=prepare?std::max(0.,-ms):std::max(0.,1500.-ms);
 return {true,prepare,!prepare&&ms>=1500.,int(std::ceil(left/100.)),std::clamp(1.-left/(prepare?preparation:1500.),0.,1.)};
}
inline std::string remaining(const Progress& state){return std::to_string(state.tenth/10)+"."+std::to_string(state.tenth%10)+" s";}
inline bool problem(const std::string& s){for(auto k:{"失败","没有","不足","未能","请先","请等待","无法","取消","未成功","重试","重测","请重做","再試行","再測定","キャンセル","できません","Retry","failed","Failed","Wait for","cancelled","not ready","not be confirmed","Not enough"})if(s.find(k)!=std::string::npos)return true;return false;}
inline void box(cairo_t* cr,double x,double y,double w,double h,double r,double a,double b,double c){
 cairo_new_sub_path(cr);cairo_arc(cr,x+w-r,y+r,r,-1.5708,0);cairo_arc(cr,x+w-r,y+h-r,r,0,1.5708);
 cairo_arc(cr,x+r,y+h-r,r,1.5708,3.14159);cairo_arc(cr,x+r,y+r,r,3.14159,4.71239);cairo_close_path(cr);cairo_set_source_rgb(cr,a,b,c);cairo_fill(cr);
}
inline void fit(cairo_t* cr,double x,double y,double w,double size,const std::string& s,double r=.93,double g=.96,double b=.99,bool center=false){
 cairo_text_extents_t ext{};cairo_set_font_size(cr,size);cairo_text_extents(cr,s.c_str(),&ext);
 if(ext.width>w){size*=w/std::max(1.,ext.width);cairo_set_font_size(cr,size);cairo_text_extents(cr,s.c_str(),&ext);}
 cairo_set_source_rgb(cr,r,g,b);cairo_move_to(cr,x+(center?(w-ext.width)/2:0)-ext.x_bearing,y);cairo_show_text(cr,s.c_str());
}
inline void action(cairo_t* cr,std::vector<Button>& buttons,int id,double x,double y,double w,double h,const std::string& label,int state=0){
 buttons.push_back({x,y,w,h,id,label});
 if(state==1)box(cr,x,y,w,h,12,.35,.90,.75);else if(state==2)box(cr,x,y,w,h,12,.06,.33,.30);else if(state<0)box(cr,x,y,w,h,12,.14,.185,.23);else box(cr,x,y,w,h,12,.17,.24,.31);
 if(state==1)fit(cr,x+8,y+h/2+9,w-16,26,label,.045,.14,.15,true);
 else fit(cr,x+10,y+h/2+8,w-20,23,label,state<0?.59:.92,state<0?.66:.97,state<0?.70:.98,true);
}
inline void smoothingSlider(cairo_t* cr,bool zh,int percent,bool drag,bool spread=false){
 using namespace finger_smoothing;
 const double y=spread?spreadY:finger_smoothing::y;
 const double x=left+(right-left)*percent/100.;
 box(cr,26,y-32,1148,64,14,.09,.145,.19);
 fit(cr,46,y+8,152,24,spread?(zh?cj("手指开合","指の開き"):"Finger spread"):(zh?cj("手指平滑","指の平滑化"):"Smoothing"));
 fit(cr,194,y+9,92,27,std::to_string(percent)+"%",.38,.94,.78,true);
 fit(cr,275,y+7,48,18,"0",.70,.81,.90,true);
 box(cr,left,y-5,right-left,10,5,.19,.28,.36);
 if(percent>0)box(cr,left,y-5,x-left,10,std::min(5.,(x-left)/2),.35,.90,.75);
 for(int i=0;i<=4;i++){
  cairo_arc(cr,left+(right-left)*i/4.,y,2.4,0,6.283185);
  cairo_set_source_rgba(cr,.88,.97,1.,.75);cairo_fill(cr);
 }
 cairo_arc(cr,x,y,drag?18:15,0,6.283185);cairo_set_source_rgb(cr,.38,.94,.78);cairo_fill(cr);
 cairo_arc(cr,x,y,6,0,6.283185);cairo_set_source_rgb(cr,.06,.19,.20);cairo_fill(cr);
 fit(cr,931,y+7,55,18,"100",.70,.81,.90,true);
 fit(cr,994,y-2,163,17,spread?(zh?cj("肩键张开","肩ボタンで開く"):"Bumper opens"):(zh?cj("全指防抖 · 0% 关","全指補正 · 0% オフ"):"All fingers · 0% off"),.80,.88,.94,true);
 fit(cr,994,y+20,163,16,spread?(zh?cj("扳机收拢 · 0% 关","トリガーで閉じる"):"Trigger closes · 0% off"):(zh?cj("越平滑，延迟越高","強いほど遅延増"):"Smoother = more lag"),.65,.77,.88,true);
}
inline void banner(cairo_t* cr,const std::string& label,bool warn,double y){
 box(cr,26,y,1148,66,12,warn?.26:.06,warn?.19:.24,warn?.12:.23);
 box(cr,38,y+15,6,36,3,warn?1.:.35,warn?.72:.92,warn?.35:.76);
 fit(cr,62,y+42,1080,23,label,warn?1.:.68,warn?.82:.99,warn?.55:.88);
}
inline void modal(cairo_t* cr,std::vector<Button>& buttons,const Progress& p,bool zh,bool grip,const std::string& fingers,int cancel,int split=-1){
 cairo_set_source_rgba(cr,.01,.035,.06,.81);cairo_paint(cr);buttons.clear();
 box(cr,108,259,984,553,28,.09,.14,.192);
 const auto stage=p.preparing?(zh?cj("准备动作","準備してください"):"Get ready"):p.saving?(zh?cj("正在确认校准结果","結果を確認中"):"Checking calibration"):(zh?cj("正在采样 · 保持不动","測定中 · 動かさずに保持"):"Sampling · hold still");
 fit(cr,168,333,864,31,stage,.43,.91,.78,true);
 fit(cr,168,454,864,p.saving?51:96,p.saving?(zh?cj("请稍候","お待ちください"):"Please wait"):remaining(p),.97,.99,1.,true);
 fit(cr,168,530,864,34,fingers,.93,.97,.99,true);
 fit(cr,155,582,890,24,split==0?(zh?cj("无名指稍靠上，轻贴握把。小指离开握把。","薬指を少し上に当て、小指を離します。"):"Touch higher with ring. Keep pinky clear."):split==1?(zh?cj("小指稍靠下，轻贴握把。无名指离开握把。","小指を少し下に当て、薬指を離します。"):"Touch lower with pinky. Keep ring clear."):grip?(zh?cj("目标手指轻贴对应感应区，无需用力按压。","対象の指でセンサーに軽く触れます。強く握る必要はありません。"):"Touch the indicated sensors gently. No need to squeeze."):(zh?cj("松开扳机，伸直目标手指，拇指离开触摸区。","トリガーを離し、対象の指を伸ばし、親指を浮かせます。"):"Release the trigger, straighten the fingers and lift thumbs clear."),.7,.80,.89,true);
 box(cr,190,625,820,18,9,.18,.25,.32);
 if(p.fraction>.002)box(cr,190,625,820*p.fraction,18,std::min(9.,410*p.fraction),.33,.89,.74);
 if(cancel>=0)action(cr,buttons,cancel,425,698,350,66,zh?cj("取消本次校准","今回の測定をキャンセル"):"Cancel calibration");
 else fit(cr,168,733,864,22,zh?cj("请保持面板开启，完成后自动保存。","パネルを開いたままにします。完了後、自動保存されます。"):"Keep the dashboard open. Results save automatically.",.72,.80,.87,true);
}
inline void meters(cairo_t* cr,bool zh,const live_meter::Samples& live){
 const char* cn[]={cj("拇指","親指"),cj("食指","人差し指"),cj("中指","中指"),cj("无名指","薬指"),cj("小拇指","小指")};const char* en[]={"Thumb","Index","Middle","Ring","Pinky"};
 for(int side=0;side<2;++side){double x=26+584*side;
  box(cr,x,527,564,330,17,.092,.137,.185);
  fit(cr,x+24,570,180,26,side?(zh?cj("右手","右手"):"Right hand"):(zh?cj("左手","左手"):"Left hand"));
  fit(cr,x+257,566,275,18,zh?cj("蓝色为原始值  /  绿色为输出","青は入力  /  緑は出力"):"Blue raw   /   Green output",.65,.78,.86);
  for(int j=0;j<5;++j){int k=side*16+1+j*3;int raw=live[k],out=live[k+1];double y=596+50*j;
   fit(cr,x+24,y+20,88,21,zh?cn[j]:en[j],.84,.90,.94);
   for(int row=0;row<2;++row){int value=row?out:raw;double h=row?11:6;double top=y+(row?10:0);
    box(cr,x+126,top,318,h,3,.16,.22,.28);
    if(value>0){double w=318*std::min(1000,value)/1000.;box(cr,x+126,top,w,h,std::min(3.,w/2),row?.32:.27,row?.90:.65,row?.74:.99);}}
   fit(cr,x+465,y+20,75,21,out<0?"—":std::to_string((out+5)/10)+"%",.43,.92,.79,true);
  }
 }
}
}
