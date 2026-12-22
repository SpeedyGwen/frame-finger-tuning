#include <openvr.h>
#include "../correction/live-meters.hpp"
#include "../correction/finger-smoothing.hpp"
#include "panel-texture.hpp"
#include "panel-lifecycle.hpp"
#include "../correction/finger-separation.hpp"
#include "../correction/frame-settings-profile.hpp"
#include "../correction/frame-settings-store.hpp"
#include "../correction/vr-trial-status.hpp"
#ifdef FRAME_UI_ALL_FINGERS_BETA
#include "../correction/frame-beta-status.hpp"
#include "../correction/frame-touch-telemetry.hpp"
#include "../correction/finger-deadzone.hpp"
#ifdef FRAME_COMPAT_OBSERVATION_UI
#include "../correction/frame-observation-status.hpp"
#include "../correction/frame-compat-ui-flow.hpp"
#endif
#endif
#include <cairo.h>
#include <algorithm>
#include <chrono>
#include <csignal>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <thread>
#include <vector>
#include <string_view>
#include <unistd.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <ctime>

namespace {
#if defined(FRAME_UI_SUPERVISED_TRIAL) || defined(FRAME_UI_ALL_FINGERS_BETA)
#ifdef FRAME_UI_ALL_FINGERS_BETA
#ifdef FRAME_FINGER_RELEASE
constexpr const char* overlayKey="frame.finger.correction.release";
#else
constexpr const char* overlayKey="frame.finger.settings.beta";
#endif
#else
constexpr const char* overlayKey="frame.finger.settings.supervised";
#endif
constexpr const char* intentName="supervised-intent.txt";
constexpr const char* statusName="supervised-status.txt";
constexpr const char* brokerName="supervised-broker.txt";
constexpr const char* requestTag="FRAME_VR_SUPERVISED_1";
[[maybe_unused]] constexpr const char* trialDescription="LEFT PINKY manual, maximum 20s. Other fingers / learning: pending.";
[[maybe_unused]] constexpr const char* trialButton="START LEFT PINKY - UP TO 20s";
constexpr const char* startMessage="LEFT PINKY only, maximum 20s; heartbeat and PC OFF required.";
#else
constexpr const char* overlayKey="frame.finger.settings.preview";
constexpr const char* intentName="trial-intent.txt";
constexpr const char* statusName="trial-status.txt";
constexpr const char* brokerName="trial-broker.txt";
constexpr const char* requestTag="FRAME_VR_TRIAL_1";
[[maybe_unused]] constexpr const char* trialDescription="Live verification: LEFT PINKY manual (5s trial). Other fingers / learning: pending.";
[[maybe_unused]] constexpr const char* trialButton="TEST LEFT PINKY - 5 SECONDS";
constexpr const char* startMessage="LEFT PINKY only, maximum 5s. PC OFF confirmation required.";
#endif
volatile std::sig_atomic_t running=1;
void stop(int){running=0;}
#ifdef FRAME_CURL
constexpr int width=1200,height=1194;
#else
constexpr int width=1200,height=850;
#endif
bool chinese=false,japanese=false;
inline const char* cj(const char* zh,const char* ja){return japanese?ja:zh;}
std::string localized(std::string_view label){
    if(!chinese)return std::string(label);
    if(label.empty()||label.front()<'A'||label.front()>'Z')return std::string(label);
    const std::pair<std::string_view,std::string_view> labels[]{
        {"STEAM FRAME - FINGER SETTINGS",cj("Steam Frame 手指追踪补偿","Steam Frame 指の補正")},
        {"ALL 8 FINGERS / SOFTWARE DEADZONE / No firmware or calibration changes",cj("左右手各四指的死区补偿","左右各 4 本のデッドゾーン")},
        {"LEFT",cj("左手","左手")},
        {"RIGHT",cj("右手","右手")},
        {"INDEX",cj("食指","人差し指")},
        {"MIDDLE",cj("中指","中指")},
        {"RING",cj("无名指","薬指")},
        {"PINKY",cj("小拇指","小指")},
        {"SELECTED",cj("已选","選択中")},
        {"SELECT",cj("未选","未選択")},
        {"DYNAMIC",cj("学习模式","学習モード")},
        {"MANUAL",cj("手动","手動")},
        {"LEARN",cj("学习","学習")},
        {"LEARNED",cj("已学习","学習済み")},
        {"READY",cj("就绪","準備完了")},
        {"WAITING",cj("等待中","待機中")},
        {"DYNAMIC: extend the selected finger, click LEARN, hold 1.5s. No automatic learning.",cj("伸直选中的手指，点击「学习」，保持 1.5 秒。","対象の指を伸ばして学習を押し、1.5 秒間保持します。")},
        {"CORRECTION: ON (click to turn OFF)",cj("补偿设置：开（点击关闭）","補正オン（押してオフ）")},
        {"CORRECTION: OFF (click to turn ON)",cj("补偿设置：关（点击开启）","補正オフ（押してオン）")},
        {"SAVE SETTINGS",cj("保存设置","設定を保存")},
        {"CLOSE",cj("关闭","閉じる")},
        {"STEAMVR AUTO-START: ON",cj("随 SteamVR 启动：开","SteamVR と同時に起動 · オン")},
        {"STEAMVR AUTO-START: OFF",cj("随 SteamVR 启动：关","SteamVR と同時に起動 · オフ")},
        {"Restart Frame to load the installed driver",cj("请重启头显以加载驱动","ヘッドセットを再起動してください")},
        {"Correction unavailable: see startup log",cj("补偿不可用，请查看启动日志","補正を使用できません。起動ログを確認してください")},
        {"Native status: DISCONNECTED",cj("补偿状态：未连接","補正 · 未接続")},
        {"Native status: ON",cj("补偿状态：开","補正 · オン")},
        {"Native status: OFF",cj("补偿状态：关","補正 · オフ")},
        {"Settings are applied and saved immediately. Closing this app stops correction.",cj("更改会立即应用并保存。关闭此工具会停止补偿。","変更は自動で保存されます。終了すると補正が停止します。")},
        {"Changes apply immediately. The previous ON/OFF setting is restored at startup.",cj("下次打开工具时会沿用此前的补偿开关设置。","次回も前回の設定を使用します。")},
        {"SteamVR auto-start preference saved.",cj("已保存自动启动设置。","自動起動を保存しました。")},
        {"Auto-start setting failed. App registration is required.",cj("无法设置自动启动，请检查 SteamVR 注册状态。","自動起動を設定できません。登録状態を確認してください。")},
        {"Turn correction ON and select this finger in DYNAMIC mode first.",cj("请先开启补偿，选中该手指并切换到学习模式。","まず補正をオンにし、この指で学習モードを選んでください。")},
        {"Learning 1.5s: hold this finger EXTENDED. Then learning freezes.",cj("正在学习，请保持该手指伸直 1.5 秒。","指を伸ばしたまま 1.5 秒間保持します。")},
        {"Learning request failed.",cj("无法开始学习。","学習を開始できません。")},
        {"Settings saved. Trial state is shown separately.",cj("设置已保存。","設定を保存しました。")},
        {"Save failed; previous profile retained.",cj("保存失败，已保留原设置。","保存に失敗しました。元の設定を保持します。")},
        {"Applied and saved. Extend a finger before clicking LEARN.",cj("已应用并保存更改。","変更を保存しました。")},
        {"Apply/save failed; check application status.",cj("应用或保存失败。","適用または保存に失敗しました。")},
        {"Language preference saved.",cj("显示语言已保存。","表示言語を保存しました。")},
        {"Could not save language preference.",cj("无法保存显示语言。","言語を保存できません。")},
        {"中文 / EN / 日本語","中文 / EN / 日本語"},
        {"Deadzone: ",cj("死区：","不感帯 ")},
    };
    for(const auto& [en,translated]:labels)if(label==en)return std::string(translated);
    return std::string(label);
}
bool saveLanguage(const std::string& path,const char* code){
    std::string temp=path+".tmp-XXXXXX";
    int fd=mkstemp(temp.data());if(fd<0)return false;
    bool ok=write(fd,code,2)==2;
    if(close(fd)!=0)ok=false;
    if(ok&&rename(temp.c_str(),path.c_str())==0)return true;
    unlink(temp.c_str());return false;
}
struct Button {double x,y,w,h;int action;std::string label;};
#include "guide.hpp"
void text(cairo_t* cr,double x,double y,double size,const std::string& label,
          double red=.94,double green=.96,double blue=1.){
    cairo_set_source_rgb(cr,red,green,blue);cairo_set_font_size(cr,size);cairo_move_to(cr,x,y);cairo_show_text(cr,localized(label).c_str());
}
vr::EVROverlayError submitIcon(vr::IVROverlay& overlay,vr::VROverlayHandle_t handle){
    constexpr int size=160;
    auto* surface=cairo_image_surface_create(CAIRO_FORMAT_ARGB32,size,size);
    auto* cr=cairo_create(surface);
    cairo_set_source_rgb(cr,.06,.10,.15);
    cairo_arc(cr,80,80,74,0,6.283185);
    cairo_fill(cr);
    cairo_set_line_cap(cr,CAIRO_LINE_CAP_ROUND);
    cairo_set_line_width(cr,20);
    cairo_set_source_rgb(cr,.26,.70,.98);
    cairo_move_to(cr,51,56);cairo_line_to(cr,51,101);cairo_stroke(cr);
    cairo_move_to(cr,80,43);cairo_line_to(cr,80,101);cairo_stroke(cr);
    cairo_set_source_rgb(cr,.37,.91,.66);
    cairo_move_to(cr,109,65);cairo_line_to(cr,109,101);cairo_stroke(cr);
    cairo_set_line_width(cr,5);
    cairo_set_source_rgb(cr,1.,.35,.40);
    cairo_move_to(cr,98,55);cairo_line_to(cr,120,55);cairo_stroke(cr);
    cairo_surface_flush(surface);
    const auto* pixels=cairo_image_surface_get_data(surface);
    std::vector<unsigned char> rgba(size*size*4);
    for(unsigned i=0;i<rgba.size();i+=4){
        rgba[i]=pixels[i+2];rgba[i+1]=pixels[i+1];rgba[i+2]=pixels[i];rgba[i+3]=pixels[i+3];
    }
    const auto result=overlay.SetOverlayRaw(handle,rgba.data(),size,size,4);
    cairo_destroy(cr);
    cairo_surface_destroy(surface);
    return result;
}
std::string requestTrial(const std::string& directory,bool start,double threshold){
    auto ticks=std::chrono::steady_clock::now().time_since_epoch().count();
    std::ostringstream nonce;nonce<<std::hex<<std::setw(16)<<std::setfill('0')<<static_cast<uint64_t>(ticks);
    std::string pattern=directory+"/trial-intent.tmp-XXXXXX";
    std::vector<char> name(pattern.begin(),pattern.end());name.push_back(0);
    int fd=mkstemp(name.data());if(fd<0)return {};
    std::ostringstream body;body<<requestTag<<' '<<time(nullptr)<<' '<<nonce.str()<<' '<<(start?"START":"STOP")<<' '<<std::setprecision(17)<<threshold<<'\n';
    auto content=body.str();
    bool ok=write(fd,content.data(),content.size())==static_cast<ssize_t>(content.size());
    if(ok&&fsync(fd)!=0)ok=false;
    if(close(fd)!=0)ok=false;
    if(ok&&rename(name.data(),(directory+"/"+intentName).c_str())!=0)ok=false;
    if(!ok){unlink(name.data());return {};}
    return nonce.str();
}
#ifdef FRAME_UI_ALL_FINGERS_BETA
std::string requestBetaLearn(const std::string& directory,unsigned row,std::chrono::steady_clock::time_point batchStart={},uint64_t session=0,uint64_t revision=0,unsigned mask=255){
    std::ostringstream nonce;nonce<<std::hex<<std::setw(16)<<std::setfill('0')<<static_cast<uint64_t>(std::chrono::steady_clock::now().time_since_epoch().count());
    std::ostringstream body;
    if(row==8){
        const auto startMs=std::chrono::duration_cast<std::chrono::milliseconds>(batchStart.time_since_epoch()).count();
        body<<"FRAME_BETA_LEARN_3 "<<time(nullptr)<<' '<<nonce.str()<<' '<<row<<' '<<startMs<<' '<<session<<' '<<revision<<' '<<mask<<'\n';
    }else body<<"FRAME_BETA_LEARN_1 "<<time(nullptr)<<' '<<nonce.str()<<' '<<row<<'\n';
    auto content=body.str(),pattern=directory+"/beta-learn.tmp-XXXXXX";std::vector<char> tmp(pattern.begin(),pattern.end());tmp.push_back(0);
    int fd=mkstemp(tmp.data());if(fd<0)return {};
    bool ok=write(fd,content.data(),content.size())==static_cast<ssize_t>(content.size());if(close(fd)!=0)ok=false;
    if(ok&&rename(tmp.data(),(directory+"/beta-learn.txt").c_str())==0)return nonce.str();
    unlink(tmp.data());return {};
}
#endif
#ifdef FRAME_COMPAT_OBSERVATION_UI
bool writeObservationRequest(const std::string& directory,const char* file,uint64_t session){
    auto pattern=directory+"/observe.tmp-XXXXXX";
    int fd=mkstemp(pattern.data());if(fd<0)return false;
    const auto now=std::chrono::duration_cast<std::chrono::milliseconds>(
        std::chrono::steady_clock::now().time_since_epoch()).count();
    auto body="FRAME_OBSERVE_1 "+std::to_string(session)+" "+std::to_string(now)+"\n";
    bool ok=write(fd,body.data(),body.size())==static_cast<ssize_t>(body.size());
    if(close(fd)!=0)ok=false;
    if(ok&&rename(pattern.c_str(),(directory+"/"+file).c_str())==0)return true;
    unlink(pattern.c_str());return false;
}
#endif
bool writeHeartbeat(const std::string& directory,uint64_t session,uint64_t sequence,uint64_t now,uint64_t revision){
    std::ostringstream body;body<<"FRAME_UI_HEARTBEAT_1 "<<session<<' '<<sequence<<' '<<now<<' '<<revision<<'\n';
    auto content=body.str();std::string pattern=directory+"/ui-heartbeat.tmp-XXXXXX";
    std::vector<char> name(pattern.begin(),pattern.end());name.push_back(0);
    int fd=mkstemp(name.data());if(fd<0)return false;
    bool ok=write(fd,content.data(),content.size())==static_cast<ssize_t>(content.size());
    if(close(fd)!=0)ok=false;
    if(ok&&rename(name.data(),(directory+"/ui-heartbeat.txt").c_str())!=0)ok=false;
    if(!ok)unlink(name.data());
    return ok;
}
}
int main(int argc,char** argv){
    bool startOff=false;
    std::string path,snapshot;bool show=false;double duration=0;
    for(int i=1;i<argc;++i){
        std::string arg=argv[i];
        if(arg=="--start-off"){startOff=true;continue;}
        if(arg=="--help"){std::cout<<"frame-finger-settings-overlay --profile FILE [--show-dashboard] [--seconds N] [--snapshot FILE]\nSettings UI. A trial requires a matching native candidate and explicit START; no firmware commands.\n";return 0;}
        if(arg=="--show-dashboard"){show=true;continue;}
        if(++i>=argc)return 2;
        if(arg=="--profile")path=argv[i];
        else if(arg=="--snapshot")snapshot=argv[i];
        else if(arg=="--seconds"){try{duration=std::stod(argv[i]);}catch(...){return 2;}if(!std::isfinite(duration)||duration<=0)return 2;}
        else return 2;
    }
    if(path.empty()||!std::filesystem::path(path).is_absolute())return 2;
    auto directory=std::filesystem::path(path).parent_path().string();
#ifdef FRAME_CURL
    int curlMode=0,readyCurl=0,actualMode=0;
    const auto modePath=directory+"/curl-mode.txt";
    {std::ifstream mf(modePath);if(!(mf>>curlMode)||curlMode<0||curlMode>30||(curlMode&3)==3)curlMode=0;curlMode&=15;}
    auto nextThumb=std::chrono::steady_clock::now();
#endif
    frame_settings::Profile profile;
#ifdef FRAME_CURL
    if(!std::filesystem::exists(path)&&!startOff&&(curlMode&15)==13){
        profile.requested=true;
        for(auto& f:profile.fingers){f.selected=true;f.dynamic=true;}
        frame_settings::resetIndexCurl(profile);
    }
#endif
    if(std::filesystem::exists(path)){
        if(!frame_settings::loadFile(path,profile)){std::cerr<<"Invalid profile; unchanged\n";return 2;}
        std::cout<<"SettingsUI: saved profile loaded; live correction OFF\n"<<std::flush;
    }
#ifdef FRAME_UI_ALL_FINGERS_BETA
    const auto pairPath=directory+"/finger-separation.txt";
    bool migratePair=!std::filesystem::exists(pairPath);
    auto pairCfg=separation::read(pairPath,&migratePair);
#ifdef FRAME_CURL
    if(migratePair){
        std::ifstream input(directory+"/dynamic-baselines.txt");
        const std::string data((std::istreambuf_iterator<char>(input)),{});
        auto upgraded=profile;
        separation::migrate(upgraded,pairCfg,frame_beta::parseBaselines(data,profile.baselineReset));
        // Write the V2 marker last. On subsequent launches even an explicitly
        // edited 0% must stay zero.
        if(!frame_settings::saveFile(path,upgraded)||!separation::save(pairPath,pairCfg))return 2;
        profile=upgraded;
    }
#endif
    if(startOff)profile.requested=false;
    if(!frame_settings::saveFile(directory+"/beta-live-profile.txt",profile))return 2;
    frame_beta::UiStatus betaStatus;
    std::chrono::steady_clock::time_point nextLearnPoll{};
    std::string pendingLearnId;
    std::chrono::steady_clock::time_point learnDeadline{},batchStarted{};
    guide::Time batchDeadline{}; bool batchPrepareUntil=false;
    guide::Time fullDeadline{};bool fullTouchAt=false;
    std::optional<std::chrono::steady_clock::time_point> resetConfirmUntil;
    std::array<std::vector<int>,8> fullTouchSamples;

    unsigned prepareSeconds=0;
    bool batchLearning=false;
    std::optional<unsigned> batchResult;
    unsigned batchPhase=0;
    frame_touch::Fingers touchSamples{};

    auto nextTouchPoll=std::chrono::steady_clock::time_point{};

#endif
    vr::EVRInitError init;vr::VR_Init(&init,vr::VRApplication_Overlay);
    if(init!=vr::VRInitError_None){std::cerr<<vr::VR_GetVRInitErrorAsEnglishDescription(init)<<'\n';return 1;}
    PanelTexture texture(width,height);
    struct Handles {
        vr::VROverlayHandle_t main=0,iconHandle=0;
        bool release(vr::IVROverlay& api){
            auto drop=[&](auto& h){
                if(!h)return;
                api.ClearOverlayTexture(h);
                const auto result=api.DestroyOverlay(h);
                if(result==vr::VROverlayError_None||result==vr::VROverlayError_InvalidHandle||
                   result==vr::VROverlayError_UnknownOverlay)h=0;
                else std::cerr<<"DestroyOverlay failed: "<<int(result)<<'\n';
            };
            drop(main);drop(iconHandle);
            return !main&&!iconHandle;
        }
    };
    struct Cleanup : Handles {
        vr::IVROverlay* overlay=nullptr;
        Handles pending;
        cairo_surface_t* surface=nullptr;cairo_t* cr=nullptr;
        std::array<cairo_surface_t*,2> controllers{};
        ~Cleanup(){
            if(overlay){release(*overlay);pending.release(*overlay);}
            for(auto* model:controllers)if(model)cairo_surface_destroy(model);
            if(cr)cairo_destroy(cr);
            if(surface)cairo_surface_destroy(surface);
            std::this_thread::sleep_for(std::chrono::milliseconds(100));
            vr::VR_Shutdown();
        }
    } cleanup;
    cleanup.overlay=vr::VROverlay();auto overlay=cleanup.overlay;if(!overlay)return 1;
    // Publish both handles only after the first frame and icon were accepted.
    panel::Wake wake;
    bool waitingVisible=false,removeFailed=false;
    // The supervisor discards stderr. Keep a small local trace without user data.
    auto tracePanel=[&](const char* phase,int code){
        const auto name=directory+"/panel-wake.log";
        int fd=open(name.c_str(),O_WRONLY|O_APPEND|O_CREAT|O_NOFOLLOW|O_NONBLOCK|O_CLOEXEC,0600);
        if(fd<0)return;
        struct stat info{};
        if(!fstat(fd,&info)&&S_ISREG(info.st_mode)&&info.st_uid==getuid()&&info.st_nlink==1){
            if(info.st_size>65536&&ftruncate(fd,0)){close(fd);return;}
            dprintf(fd,"panel %s code=%d remaining=%d\n",phase,code,wake.remaining);
        }
        close(fd);
    };
    auto createOverlay=[&](Handles& h)->bool{
        if(!cleanup.release(*overlay)||!h.release(*overlay)){tracePanel("release",-1);return false;}
        auto rc=overlay->CreateDashboardOverlay(overlayKey,cj("Frame 指尖调校","Frame 指の調整"),&h.main,&h.iconHandle);
        vr::HmdVector2_t scale{{float(width),float(height)}};
        if(!rc)rc=overlay->SetOverlayWidthInMeters(h.main,1.4f);
        if(!rc)rc=overlay->SetOverlayInputMethod(h.main,vr::VROverlayInputMethod_Mouse);
        if(!rc)rc=overlay->SetOverlayMouseScale(h.main,&scale);
        if(!rc){
            const auto closeFlag=overlay->SetOverlayFlag(h.main,vr::VROverlayFlags_EnableControlBarClose,true);
            if(closeFlag)tracePanel("controlBarClose",int(closeFlag));
        }
        tracePanel("createOverlay",int(rc));
        return !rc;
    };
    if(!texture.initialize()){std::cerr<<"Could not initialize the panel texture\n";return 1;}
    cleanup.surface=cairo_image_surface_create(CAIRO_FORMAT_ARGB32,width,height);cleanup.cr=cairo_create(cleanup.surface);
    if(cairo_surface_status(cleanup.surface)!=CAIRO_STATUS_SUCCESS||cairo_status(cleanup.cr)!=CAIRO_STATUS_SUCCESS)return 1;
#ifdef FRAME_UI_ALL_FINGERS_BETA
    const auto languagePath=directory+"/language.txt";
    {std::ifstream language(languagePath);std::string saved;language>>saved;chinese=saved!="en";japanese=saved=="ja";}
#endif
    cairo_select_font_face(cleanup.cr,japanese?"Noto Sans CJK JP":"Noto Sans CJK SC",CAIRO_FONT_SLANT_NORMAL,CAIRO_FONT_WEIGHT_NORMAL);
    const auto models=std::filesystem::path(path).parent_path().parent_path().parent_path()/"visual-assets";
    for(unsigned side=0;side<cleanup.controllers.size();++side){
        const auto image=models/(side?"right.png":"left.png");
        auto* surface=cairo_image_surface_create_from_png(image.c_str());
        if(cairo_surface_status(surface)==CAIRO_STATUS_SUCCESS)cleanup.controllers[side]=surface;
        else cairo_surface_destroy(surface);
    }
    std::vector<Button> buttons;
    bool dirty=true,iconReady=false;std::string message="Preferences do not start correction. Trial requires the guarded broker.";
#ifdef FRAME_UI_ALL_FINGERS_BETA
    message="Changes apply immediately. The previous ON/OFF setting is restored at startup.";
#endif
#ifdef FRAME_UI_ALL_FINGERS_BETA
    bool autoLaunch=vr::VRApplications()->GetApplicationAutoLaunch(overlayKey);
#endif
    std::string startupIssue;
    bool waitingReferences=false;
#ifdef FRAME_COMPAT_OBSERVATION_UI
    std::string compatLine, compatVerdict;
    unsigned compatWitnessed=0;
    frame_compat_ui::Flow compatFlow;
    int64_t compatPolled=-1;
#endif
    std::string trialId,trialStatus="No trial requested";
    bool brokerReady=false,trialPending=false;
    std::signal(SIGINT,stop);std::signal(SIGTERM,stop);auto start=std::chrono::steady_clock::now();
    uint64_t heartbeatSession=static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::milliseconds>(start.time_since_epoch()).count());
    uint64_t heartbeatSequence=0,profileRevision=1;auto nextHeartbeat=start;
#ifdef FRAME_UI_ALL_FINGERS_BETA
    live_meter::Bus meterBus;
    const auto smoothingPath=directory+"/smoothing.txt";
    int smoothing=finger_smoothing::load(smoothingPath),savedSmoothing=smoothing;
    const auto spreadPath=directory+"/spread.txt";
    int spreadAmount=finger_smoothing::load(spreadPath,finger_smoothing::initialSpread),savedSpread=spreadAmount;
    meterBus.setSpread(spreadAmount);
    const auto spreadModePath=directory+"/spread-mode.txt";
    int spreadMode=finger_smoothing::loadMode(spreadModePath);
    meterBus.setSpreadMode(spreadMode);
    const auto spreadDzPath=directory+"/spread-deadzone.txt";
    bool spreadDz=finger_smoothing::load(spreadDzPath,0)==1;
    meterBus.setSpreadDeadzone(spreadDz);
    enum class Slider {None,Smoothing,Spread};
    auto dragging=Slider::None;
    auto sliderDevice=vr::k_unTrackedDeviceIndexInvalid;
    meterBus.setSmoothing(smoothing);
    live_meter::Samples live{};live.fill(-1);
    uint64_t liveStamp=0;
    const auto zonePath=directory+"/thumb-space.txt";
    bool pairPage=false;int pairStep=-1;
    guide::Time pairAt{};
    std::array<separation::Capture,2> pairCapture{};
    std::array<separation::Draft,2> pairDraft{};
    auto zoneCfg=live_meter::zones(zonePath);
    const auto thumbPath=directory+"/thumb-calibration.txt";
    auto thumbs=live_meter::read(thumbPath);
    bool quickPage=true,wasBusy=false;
    panel::Confirmation exitMenu;
    const auto showReqPath=directory+"/show-panel.req";
    int thumbCapture=0,thumbDone=0,singleRow=-1;
    int maxRow=-1;
    int zeroCount=-1,fullCount=-1;
    unsigned zeroDone=0,zeroPrior=0;
    std::string zeroMiss,fullMiss;
    auto missName=[&](unsigned j){const char* cn[]={cj("拇指","親指"),cj("食指","人差し指"),cj("中指","中指"),cj("无名指","薬指"),cj("小拇指","小指")};const char* en[]={"thumb","index","middle","ring","pinky"};
        return std::string(chinese?(j<5?cj("左","左"):cj("右","右")):(j<5?"L ":"R "))+(chinese?cn[j%5]:en[j%5]);};
    auto missing=[&](unsigned bits,bool){std::string out;int count=0;for(unsigned j=0;j<10;++j){
        if(!(bits&(1u<<j))){if(count<3)out+=(count?" / ":"")+missName(j);++count;}}
        if(count>3)out+=" …";
        return out;};
    auto noticeUntil=guide::Time{};auto nextProgress=noticeUntil;auto singleStart=noticeUntil;
    std::string previousMessage=message;
    const auto toast=[&](std::string info){message=std::move(info);previousMessage=message;noticeUntil=live_meter::Clock::now()+std::chrono::seconds(5);dirty=true;};
    const auto setSlider=[&](double x){
        if(!std::isfinite(x))return;
        const int value=finger_smoothing::percent(x,dragging==Slider::Spread);
        if(dragging==Slider::Spread){
            if(value!=spreadAmount){spreadAmount=value;meterBus.setSpread(value);dirty=true;}
        }else if(value!=smoothing){smoothing=value;meterBus.setSmoothing(value);dirty=true;}
    };
    const auto finishSlider=[&]{
        bool fan=dragging==Slider::Spread;
        dragging=Slider::None;dirty=true;
        int& value=fan?spreadAmount:smoothing;
        int& saved=fan?savedSpread:savedSmoothing;
        if(saved==value)return;
        if(finger_smoothing::save(fan?spreadPath:smoothingPath,value))saved=value;
        else{
            value=saved;
            if(fan)meterBus.setSpread(saved);else meterBus.setSmoothing(saved);
            toast(chinese?cj("设置保存失败，已恢复原值。","保存できないため元の値に戻しました。"):"Could not save setting. Previous value restored.");
        }
    };
    bool thumbFull=false,partialDirty=false,wasVisible=false;
    auto thumbAt=live_meter::Clock::time_point{};
    auto nextDisplay=thumbAt,nextHousekeeping=thumbAt;
    std::array<std::vector<int>,2> thumbValues;
    const auto saveThumbs=[&](const live_meter::Config& config){
        if(!live_meter::save(thumbPath,config))return false;
        thumbs=config;
        return true;
    };
    auto startThumb=[&](int mask,bool full,live_meter::Clock::time_point at){
        thumbCapture=mask;thumbDone=0;thumbFull=full;thumbAt=at;
        for(auto& v:thumbValues)v.clear();
    };
    auto batchApplied=std::optional<unsigned>{};
    const auto finishThumb=[&]{
        auto cfg=thumbs;thumbDone=0;
        for(int i=0;i<2;++i)
            if(thumbCapture&(1<<i)){
                auto next=cfg[i];
                if(live_meter::learn(next,thumbValues[i],thumbFull)&&(thumbFull||(next.low<=620&&next.high-next.low>=200))){
                    cfg[i]=next;thumbDone|=1<<i;
                }
            }
        if(thumbDone&&!saveThumbs(cfg))thumbDone=0;
        if(thumbCapture!=3&&!batchLearning&&!batchApplied){
            message=thumbDone?(chinese?cj("拇指校准已保存。","親指の調整を保存しました。"):"Thumb calibration saved."):
                (chinese?cj("拇指读数不足、波动太大或行程太短，保留原值。","親指の入力が不安定か範囲が不足しています。前の値を保持します。"):"Insufficient or unstable thumb range. Previous values kept.");
        }
        thumbCapture=0;dirty=true;
    };
    auto lastActionTime=live_meter::Clock::time_point{};
    const auto effectiveMode=[&]{return curlMode&15;};
    const auto pairReady=[&]{return profile.requested&&betaStatus.valid&&betaStatus.on&&(effectiveMode()&4)&&(actualMode&4)&&readyCurl;};
    const auto batchReady=[&]{
        return profile.requested&&betaStatus.valid&&betaStatus.on&&betaStatus.witnessed!=0;
    };
    const auto fullTouchReady=[&]{
        constexpr unsigned gripFingers=0xff;
        return profile.requested&&betaStatus.valid&&betaStatus.on&&(betaStatus.witnessed&gripFingers);
    };
    const auto finishFullTouch=[&]{
        auto next=profile;
        unsigned count=0,mask=(thumbDone&1?1u:0u)|(thumbDone&2?32u:0u);
        for(unsigned row=0;row<8;++row){
            if(maxRow>=0&&int(row)!=maxRow)continue;
            auto& samples=fullTouchSamples[row];
            if(samples.size()<8)continue;
            auto middle=samples.begin()+samples.size()/2;
            std::sort(samples.begin(),samples.end());
            if(samples[samples.size()*4/5]-samples[samples.size()/5]>150)continue;
            const double measured=*middle/1000.;
            const auto& finger=profile.fingers[row];
            const double lower=finger.dynamic&&touchSamples[row].cutoff>=0?
                touchSamples[row].cutoff/1000.:finger.threshold;
            if(measured<.25||measured+1e-6<lower+.20)continue;
            next.fingers[row].selected=true;next.fingers[row].fullTouch=measured;mask|=1u<<(row/4*5+1+row%4);
            ++count;
        }
        const auto live=directory+"/beta-live-profile.txt";
        if(count&&(!frame_settings::saveFile(live,next)||!frame_settings::saveFile(path,next))){
            frame_settings::saveFile(live,profile);
            message=chinese?cj("满触阈值保存失败。","最大値の保存に失敗しました。"):"Could not save full-touch thresholds.";
            return;
        }
        profile=next;++profileRevision;
        count+=__builtin_popcount(static_cast<unsigned>(thumbDone));
        if(maxRow>=0){
            message=missName(maxRow/4*5+1+maxRow%4)+(count?(chinese?cj(" · 满触已保存"," · 最大値を保存しました"):" · Max saved"):(chinese?cj(" · 读数不稳或行程不足，请重试"," · 入力が不安定か範囲不足です。再試行してください"):" · Retry, unstable or short range"));
            return;
        }
        fullCount=int(count);fullMiss=missing(mask,true);
        message=count==10?(chinese?cj("十指握紧校准完成。","全 10 本の最大値を保存しました。"):"Grip calibration complete."):(chinese?cj("满触校准成功 ","最大値を保存 "):"Full-touch calibrated ")+std::to_string(count)+
            (chinese?cj(" / 10 指，其余保留原值"," / 10 本、他は前の値を保持"):" / 10 fingers. Other values retained.");
    };
    const auto beginBatch=[&]{
        auto before=profile;
        bool changed=false;
        for(auto& finger:profile.fingers){
            changed|=!finger.selected||!finger.dynamic;
            finger.selected=true;finger.dynamic=true;
        }
        const auto live=directory+"/beta-live-profile.txt";
        if(changed||!std::filesystem::exists(path)){
            if(!frame_settings::saveFile(live,profile)||!frame_settings::saveFile(path,profile)){
                profile=before;
                frame_settings::saveFile(live,before);
                message="Apply/save failed; check application status.";
                return;
            }
            ++profileRevision;
        }
        batchStarted=std::chrono::steady_clock::now();
        zeroPrior=quickPage&&zeroCount>0&&zeroCount<10?zeroDone:0;
        unsigned need=0;
        for(unsigned j=0;j<8;++j)if(!(zeroPrior&(1u<<(j/4*5+1+j%4))))need|=1u<<j;
        pendingLearnId=requestBetaLearn(directory,8,batchStarted,heartbeatSession,profileRevision,need);
        if(pendingLearnId.empty()&&changed){
            profile=before;
            frame_settings::saveFile(live,before);
            frame_settings::saveFile(path,before);
            ++profileRevision;
        }
        batchLearning=!pendingLearnId.empty();
        if(batchLearning){
            batchPhase=0;batchResult.reset();startThumb(((zeroPrior&1)?0:1)|((zeroPrior&32)?0:2),false,batchStarted);
            learnDeadline=batchStarted+std::chrono::seconds(7);
            message=chinese?cj("采样中，请保持双手伸直。","測定中です。両手を開いたままにしてください。"):"Sampling. Keep both hands open.";
        }else message="Learning request failed.";
    };
#endif
    auto hidePanel=[&](const char* reason){
        if(wake.hidden)return;
        exitMenu.cancel();
        wake.hide();
        cleanup.release(*overlay);
        iconReady=false;show=false;waitingVisible=false;buttons.clear();
        tracePanel(reason,0);
    };
    const char* fingers[]{"INDEX","MIDDLE","RING","PINKY"};
    while(running&&(duration==0||std::chrono::duration<double>(std::chrono::steady_clock::now()-start).count()<duration)){
        auto heartbeatNow=std::chrono::steady_clock::now();
#ifdef FRAME_UI_ALL_FINGERS_BETA
        if(auto* system=vr::VRSystem()){
            vr::VREvent_t global{};
            while(system->PollNextEvent(&global,sizeof(global))){
                if(global.eventType==vr::VREvent_Quit)running=0;
                else if(global.eventType==vr::VREvent_OverlayClosed&&!wake.hidden&&
                        ((cleanup.main&&global.data.overlay.overlayHandle==cleanup.main)||
                         (cleanup.iconHandle&&global.data.overlay.overlayHandle==cleanup.iconHandle))){
                    hidePanel("controlBarClose");
                }
            }
        }
        if(!running)break;
        const bool meterVisible=!wake.hidden&&cleanup.main&&overlay->IsOverlayVisible(cleanup.main);
        if(waitingVisible&&meterVisible){tracePanel("visible",0);waitingVisible=false;}
        if(!meterVisible&&dragging!=Slider::None)finishSlider();
        if(meterVisible!=wasVisible){wasVisible=meterVisible;dirty=true;meterBus.visible(meterVisible);}
        if(meterVisible&&heartbeatNow>=nextDisplay){
            nextDisplay=heartbeatNow+std::chrono::milliseconds(15);
            live_meter::Samples nowSample{};uint64_t sampleAt=0;
            bool good=meterBus.get(nowSample,sampleAt);
            if(!good){nowSample.fill(-1);}

            for(unsigned v=0;v<live.size();++v)
                if((v>=56&&v<58&&nowSample[v]!=live[v])||(nowSample[v]<0)!=(live[v]<0)||(nowSample[v]+5)/10!=(live[v]+5)/10)partialDirty=true;
            // Source changes also affect the static text in Quick setup.
            if(quickPage)for(int side=0;side<2;side++)for(int i=1;i<=4;i++){
                const int n=side*16+1+i*3;
                if((live[n]<0&&live[n+1]>=0)!=(nowSample[n]<0&&nowSample[n+1]>=0))dirty=true;
            }
            live=nowSample;
            if(good&&sampleAt!=liveStamp){
                if(pairStep>=0&&heartbeatNow>=pairAt&&heartbeatNow<pairAt+std::chrono::milliseconds(1500)){
                    for(int side=0;side<2;++side){
                        const unsigned mask=12u<<(side*4);
                        if((betaStatus.witnessed&mask)==mask)pairCapture[side].add(live,side,pairStep);
                    }
                }
                if(thumbCapture&&heartbeatNow>=thumbAt&&heartbeatNow<thumbAt+std::chrono::milliseconds(1500)){
                    for(unsigned side=0;side<2;++side){
                        const auto v=live[16*side+1];
                        if((thumbCapture&(1<<side))&&v>=0)thumbValues[side].push_back(v);
                    }
                }
                if(fullTouchAt&&heartbeatNow>=fullDeadline&&heartbeatNow<fullDeadline+std::chrono::milliseconds(1500)){
                    for(unsigned row=0;row<8;++row){
                        if(maxRow>=0&&int(row)!=maxRow)continue;
                        auto v=live[(row/4)*16+6+(row%4)*3]; // unfiltered calibration source
                        if((betaStatus.witnessed&(1u<<row))&&v>=0)fullTouchSamples[row].push_back(v);
                    }
                }
            }
            liveStamp=sampleAt;
        }
        if(pairStep>=0){
            if(!meterVisible||!pairReady()){
                pairStep=-1;toast(chinese?cj("分指采样已取消，保留原值。","連動の測定をキャンセルしました。前の値を保持します。"):"Capture cancelled. Previous settings kept.");
            }else if(heartbeatNow>=pairAt+std::chrono::milliseconds(1500)){
                auto next=pairCfg;auto drafts=pairDraft;bool save=false;
                std::string report;
                for(int side=0;side<2;++side){
                    if(pairStep==1&&!drafts[side].steps)continue;
                    auto& d=drafts[side];auto& cap=pairCapture[side];
                    report+=side?(chinese?cj("   右手 · ","   右手 · "):"   Right · "):(chinese?cj("左手 · ","左手 · "):"Left · ");
                    if(live[44+2*side]<0||live[45+2*side]<0||cap.window!=separation::ranges(live,side)||
                       (pairStep==1&&d.hand.window!=cap.window)||!d.accept(cap,pairStep)){
                        if(pairStep==0||d.hand.window!=separation::ranges(live,side))d={};
                        report+=cap.bend.empty()?(chinese?cj("等待输入","入力待ち"):"No data"):!separation::wide(cap.window)?(chinese?cj("请重做基础校准","基本調整をやり直してください"):"Redo basic setup"):(pairStep==0?
                            (chinese?cj("重试：无名指稍靠上，小指抬起","再試行：薬指を少し上に、小指を離す"):"Retry with ring higher, pinky lifted"):
                            (chinese?cj("重试：小指稍靠下，无名指抬起","再試行：小指を少し下に、薬指を離す"):"Retry with pinky lower, ring lifted"));
                    }else if(d.steps==3){
                        next[side]=d.hand;d={};save=true;report+=chinese?cj("已保存","保存済み"):"Saved";
                    }else report+=chinese?cj("已采集，继续第 2 步","測定済み、手順 2 へ"):"Ready for step 2";
                }
                if(save&&!separation::save(pairPath,next))toast(chinese?cj("保存失败，保留原值，请重试。","保存に失敗しました。再試行してください。"):"Save failed. Retry.");
                else {pairCfg=next;pairDraft=drafts;toast(report);}
                pairStep=-1;
            }
        }
        if(thumbCapture){
            if(!meterVisible||!batchReady()){
                thumbCapture=0;thumbDone=0;dirty=true;
                message=chinese?cj("拇指校准已取消。","親指の調整をキャンセルしました。"):"Thumb calibration cancelled.";
            }else if(heartbeatNow>=thumbAt+std::chrono::milliseconds(1500))finishThumb();
            else if(heartbeatNow>=lastActionTime){
                lastActionTime=heartbeatNow+std::chrono::milliseconds(200);dirty=true;
            }
        }
        if(batchApplied&&!thumbCapture){

            unsigned mask=(thumbDone&1?1u:0u)|(thumbDone&2?32u:0u);
            for(unsigned j=0;j<8;++j)if(*batchApplied&(1u<<j))mask|=1u<<(j/4*5+1+j%4);
            mask|=zeroPrior;zeroDone=mask;const int n=__builtin_popcount(mask);zeroCount=n;
            zeroMiss=missing(mask,false);
            message=n==10?(chinese?cj("十指归零完成。","全 10 本のゼロ点を保存しました。"):"All ten fingers calibrated."):(chinese?cj("本次校准成功 ","測定成功 "):"Calibrated ")+std::to_string(n)+(chinese?cj(" / 10 指，未成功的手指保留原值。"," / 10 本、他は前の値を保持。"):" / 10 fingers. Other values kept.");
            batchApplied.reset();dirty=true;
        }
        if(heartbeatNow>=nextTouchPoll){
            nextTouchPoll=heartbeatNow+std::chrono::milliseconds(meterVisible?150:450);
            std::ifstream status(directory+"/touch-status.txt");
            char body[193]{};status.read(body,sizeof(body));
            const auto sample=frame_touch::parse(std::string(body,static_cast<size_t>(status.gcount())),time(nullptr));
            for(unsigned j=0;j<8;++j)if(touchSamples[j].cutoff!=sample[j].cutoff)dirty=true;
            touchSamples=sample;
        }
        if(resetConfirmUntil&&(!meterVisible||heartbeatNow>=*resetConfirmUntil)){
            resetConfirmUntil.reset();dirty=true;
        }
        if(exitMenu.refresh(heartbeatNow,meterVisible,buttons))dirty=true;
        if(fullTouchAt){
            if(!meterVisible||!fullTouchReady()){
                fullTouchAt=false;thumbCapture=0;thumbDone=0;
                message=chinese?cj("满触校准已取消。","最大値の測定をキャンセルしました。"):"Full-touch calibration cancelled.";
            }else if(heartbeatNow>=fullDeadline+std::chrono::milliseconds(1500)){
                finishFullTouch();
                fullTouchAt=false;
            }
            if(!fullTouchAt)dirty=true;
        }
#endif
        if(heartbeatNow>=nextHeartbeat){
            meterBus.visible(meterVisible);
            nextHeartbeat=heartbeatNow+std::chrono::milliseconds(100);
            writeHeartbeat(directory,heartbeatSession,++heartbeatSequence,
                static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::milliseconds>(heartbeatNow.time_since_epoch()).count()),profileRevision);
        }
#ifdef FRAME_UI_ALL_FINGERS_BETA
        if(heartbeatNow>=nextHousekeeping){
            nextHousekeeping=heartbeatNow+std::chrono::milliseconds(meterVisible?60:250);
            {
                std::error_code ec;
                if(wake.hidden){
                    cleanup.release(*overlay);
                    cleanup.pending.release(*overlay);
                }
                const auto st=std::filesystem::symlink_status(showReqPath,ec);
                if(!ec&&std::filesystem::is_regular_file(st)){
                    if(std::filesystem::remove(showReqPath,ec)){
                        removeFailed=false;
                        if(wake.hidden)wake.request(heartbeatNow);
                        else show=true;
                        tracePanel("consumed",0);
                    }else if(!removeFailed){
                        tracePanel("remove",ec.value());removeFailed=true;
                    }
                }
            }
            std::ifstream issueFile(directory+"/startup-issue.txt");std::string issue;
            std::getline(issueFile,issue);
            if(issue!="RESTART_REQUIRED"&&issue!="START_FAILED")issue.clear();
            if(issue!=startupIssue){startupIssue=issue;dirty=true;}
#ifdef FRAME_COMPAT_OBSERVATION_UI
            const auto wall=time(nullptr);
            if(wall!=compatPolled){
                std::error_code refError;
                bool pending=std::filesystem::is_regular_file(directory+"/reference-pending",refError);
                if(waitingReferences!=pending){waitingReferences=pending;dirty=true;}
                compatPolled=wall;
                std::ifstream status(directory+"/compat-status.txt");
                char body[161]{};
                status.read(body,sizeof(body));
                auto diagnostic=frame_observation::parseDiagnosticStatus(std::string(body,static_cast<size_t>(status.gcount())),wall);
                std::string line;
                if(diagnostic.verdict=="structurally_compatible")
                    line="Structural candidate; correction unavailable";
                else if(diagnostic.verdict=="restore_failed")line="restart_required";
                else if(diagnostic.verdict=="rejected")
                    line=diagnostic.reason;
                if(line!=compatLine||diagnostic.verdict!=compatVerdict||diagnostic.witnessed!=compatWitnessed){
                    compatLine=std::move(line);compatVerdict=diagnostic.verdict;
                    compatWitnessed=diagnostic.witnessed;dirty=true;
                }
                const auto command=compatFlow.next(compatVerdict,profile.requested
#ifdef FRAME_CURL
                   ||curlMode!=0
#endif
                );
                if(command!=frame_compat_ui::Command::None){
                    const char* file=command==frame_compat_ui::Command::Observe?"observe-request.txt":"observe-activate.txt";
                    if(!frame_settings::saveFile(directory+"/beta-live-profile.txt",profile)||
                       !writeObservationRequest(directory,file,heartbeatSession)){
                        compatFlow.failed();profile.requested=false;++profileRevision;
                        frame_settings::saveFile(directory+"/beta-live-profile.txt",profile);
                        frame_settings::saveFile(path,profile);
                        message=chinese?cj("无法保存补偿请求。","補正要求を保存できません。"):"Could not save correction request.";
                    }
                    dirty=true;
                }
            }
#endif
            std::ifstream input(directory+"/beta-status.txt");std::string content((std::istreambuf_iterator<char>(input)),{});
            auto latest=frame_beta::parseUiStatus(content,time(nullptr));
            const auto learnWall=time(nullptr);
            if(!pendingLearnId.empty()&&heartbeatNow>=nextLearnPoll){
                nextLearnPoll=heartbeatNow+std::chrono::milliseconds(50);
                std::ifstream result(directory+"/learn-result.txt");
                char buffer[129]{};result.read(buffer,sizeof(buffer));
                std::string body(buffer,static_cast<size_t>(result.gcount()));
                if(batchLearning){
                    if(auto applied=frame_beta::parseBatchLearnResult(body,pendingLearnId,learnWall)){
                        batchResult=*applied;
                        batchApplied=*applied;
                        pendingLearnId.clear();batchLearning=false;dirty=true;
                    }
                }
                auto outcome=frame_beta::parseLearnResult(body,pendingLearnId,learnWall);
                if(outcome!=frame_beta::LearnOutcome::Invalid){
                    pendingLearnId.clear();
                    message=outcome==frame_beta::LearnOutcome::SaveFailed?
                        (chinese?cj("仅本次生效，写入失败。请检查空间后重新归零。","一時適用のみ。保存できません。空き容量を確認し再調整してください。"):"Applied for this session only. Check free space and retry."):
                        outcome==frame_beta::LearnOutcome::Applied?(chinese?cj("已应用学习结果。","学習結果を適用しました。"):"Learning applied."):
                        (chinese?cj("输入样本不足，已保留原补偿值。","サンプル不足です。前の値を保持します。"):"Not enough input samples; previous baseline kept.");
                    dirty=true;
                }else if(!pendingLearnId.empty()&&std::chrono::steady_clock::now()>=learnDeadline){
                    pendingLearnId.clear();batchLearning=false;
                    message=chinese?cj("无法确认学习结果。","学習結果を確認できません。"):"Learning result could not be confirmed.";
                    dirty=true;
                }
            }
            if(batchLearning){
                auto elapsed=std::chrono::steady_clock::now()-batchStarted;
                unsigned phase=elapsed<std::chrono::milliseconds(1500)?0:1;
                if(phase!=batchPhase){batchPhase=phase;dirty=true;}
            }
            if(latest.valid!=betaStatus.valid||latest.on!=betaStatus.on||latest.present!=betaStatus.present||latest.witnessed!=betaStatus.witnessed||latest.learned!=betaStatus.learned){betaStatus=latest;dirty=true;}
            if(batchPrepareUntil){
                if(!batchReady()||!meterVisible){
                    batchPrepareUntil=false;dirty=true;
                    message=chinese?cj("全部校准已取消。","一括調整をキャンセルしました。"):"Batch calibration cancelled.";
                }else if(heartbeatNow>=batchDeadline){
                    batchPrepareUntil=false;beginBatch();dirty=true;
                }else{
                    const auto left=std::chrono::ceil<std::chrono::seconds>(batchDeadline-heartbeatNow).count();
                    if(prepareSeconds!=static_cast<unsigned>(left)){prepareSeconds=static_cast<unsigned>(left);dirty=true;}
                }
            }
        }
#endif
        vr::VREvent_t event{};
        {
            std::ifstream broker(directory+"/"+brokerName);
            std::string content((std::istreambuf_iterator<char>(broker)),{});
            bool ready=content.size()<=128&&frame_settings::brokerReady(content,time(nullptr));
            if(ready!=brokerReady){brokerReady=ready;dirty=true;}
        }
        if(!trialId.empty()){
            std::ifstream status(directory+"/"+statusName);
            std::string content((std::istreambuf_iterator<char>(status)),{});
            std::string latest=content.size()<=256?frame_settings::trialStatus(content,trialId,time(nullptr)):"Status unconfirmed";
            if(latest=="STOPPED"||latest=="ERROR")trialPending=false;
            if(latest!=trialStatus){trialStatus=latest;dirty=true;}
        }
        while(running&&!wake.hidden&&cleanup.iconHandle&&overlay->PollNextOverlayEvent(cleanup.iconHandle,&event,sizeof(event))){
            if(event.eventType==vr::VREvent_Quit){running=0;break;}
            if(event.eventType==vr::VREvent_OverlayClosed){hidePanel("controlBarClose");break;}
        }
        while(running&&!wake.hidden&&cleanup.main&&overlay->PollNextOverlayEvent(cleanup.main,&event,sizeof(event))){
            if(event.eventType==vr::VREvent_Quit){running=0;continue;}
            if(event.eventType==vr::VREvent_OverlayClosed){hidePanel("controlBarClose");break;}
            if(!meterVisible)continue;
            if(event.eventType==vr::VREvent_MouseMove){
                if(dragging!=Slider::None&&event.trackedDeviceIndex==sliderDevice)setSlider(event.data.mouse.x);
                continue;
            }
            if((event.eventType!=vr::VREvent_MouseButtonUp&&event.eventType!=vr::VREvent_MouseButtonDown)
                ||event.data.mouse.button!=vr::VRMouseButton_Left)continue;
            if(dragging!=Slider::None&&event.trackedDeviceIndex!=sliderDevice)continue;
            const bool canSlide=meterVisible&&!pairPage&&pairStep<0&&!thumbCapture&&!batchPrepareUntil&&!fullTouchAt&&pendingLearnId.empty();
            const double slideX=event.data.mouse.x,slideY=height-event.data.mouse.y;
            const auto over=!canSlide?Slider::None:finger_smoothing::hit(slideX,slideY)?Slider::Smoothing:
                 finger_smoothing::hit(slideX,slideY,finger_smoothing::spreadY)?Slider::Spread:Slider::None;
            if(event.eventType==vr::VREvent_MouseButtonDown){
                if(over!=Slider::None){sliderDevice=event.trackedDeviceIndex;dragging=over;dirty=true;setSlider(slideX);}
                continue;
            }
            if(dragging!=Slider::None||over!=Slider::None){
                if(dragging==Slider::None)dragging=over;
                setSlider(slideX);finishSlider();continue;
            }
            double x=event.data.mouse.x,y=height-event.data.mouse.y;
            for(const auto& button:buttons)if(x>=button.x&&x<button.x+button.w&&y>=button.y&&y<button.y+button.h){
                int action=button.action;
                if((pairStep>=0||thumbCapture||batchPrepareUntil||fullTouchAt||!pendingLearnId.empty())&&action!=701){break;}
                const bool armed=exitMenu.until.has_value();
                const auto choice=exitMenu.click(action,std::chrono::steady_clock::now());
                if(armed||choice!=panel::Choice::Other)dirty=true;
                const double buttonX=button.x,buttonWidth=button.w;
                if(armed)buttons.clear();
                if(choice==panel::Choice::Exit){running=0;break;}
                if(choice==panel::Choice::Hide){
                    hidePanel("hide");
                    break;
                }
                if(choice!=panel::Choice::Other){buttons.clear();break;}
                if(action==702){pairPage=!pairPage;noticeUntil={};pairDraft={};dirty=true;buttons.clear();break;}
                if(action==713){
                    if(!canSlide)break;
                    const int next=finger_smoothing::nextMode(spreadMode);
                    if(finger_smoothing::save(spreadModePath,next)){
                        spreadMode=next;meterBus.setSpreadMode(next);
                        toast(next==1?(chinese?cj("开合只移动食指","人差し指のみ開閉"):"Only the index finger spreads"):
                              next==2?(chinese?cj("四指开合，拇指独立","親指を除く4指を開閉"):"Four fingers spread. Thumb stays independent."):
                              (chinese?cj("全指开合，包含拇指","親指を含む全指を開閉"):"All mapped fingers spread, including the thumb"));
                    }else toast(chinese?cj("保存失败，保留原值。","保存できません。元の値を保持します。"):"Save failed. Previous value kept.");
                    dirty=true;break;
                }
                if(action==712){
                    if(!canSlide)break;
                    if(!finger_smoothing::save(spreadDzPath,!spreadDz)){
                        toast(chinese?cj("保存失败，保留原值。","保存できません。元の値を保持します。"):"Save failed. Previous value kept.");
                        break;
                    }
                    spreadDz=!spreadDz;
                    meterBus.setSpreadDeadzone(spreadDz);
                    toast(spreadDz?(chinese?cj("开合使用食指死区。请开启补偿，在精细调节中设置食指死区。","開きに人差し指の不感帯を適用。補正をオンにし、詳細設定で調整します。"):"Spread uses the index deadzone. Enable correction and adjust it in Fine tuning."):
                        (chinese?cj("开合使用原始电容比例，不受食指死区影响。","開きは生の静電容量の比率を使用します。"):"Spread uses the raw bumper and trigger ratio."));
                    dirty=true;break;
                }
                if(action==703||action==704){
                    if(!(effectiveMode()&4))toast(chinese?cj("请先开启五指纯电容。","まず全指の静電容量検出をオンにしてください。"):"Enable all capacitive tracking first.");
                    else if(!pairReady())toast(chinese?cj("请先开启补偿，等待手柄输入。","まず補正をオンにして入力を待ってください。"):"Enable correction and wait for controllers.");
                    else if(!separation::wide(separation::ranges(live,0))&&!separation::wide(separation::ranges(live,1)))toast(chinese?cj("请先完成张手和握紧校准，确保两指启用且行程足够。","基本調整を完了し、両指の補正と可動範囲を確認してください。"):"Complete basic setup. Enable both fingers and check their ranges.");
                    else if(action==704&&!pairDraft[0].steps&&!pairDraft[1].steps)toast(chinese?cj("请先采集无名指。","まず薬指を測定してください。"):"Measure the ring finger first.");
                    else {pairCapture={};pairStep=action-703;pairAt=heartbeatNow+std::chrono::seconds(2);dirty=true;}
                    break;
                }
                if(action>=705&&action<=707){
                    auto next=pairCfg;bool measured=false;
                    for(auto& h:next){if(action==706){if(h.saved){h.mode=2;measured=true;}else h.mode=1;}
                        else h.mode=action==705?1:0;}
                    if(action==706&&!measured){
                        toast(chinese?cj("请先完成两步采集。","まず両方の測定を完了してください。"):"Complete both steps first.");
                        break;
                    }
                    auto edited=profile;
                    if(action==705)separation::preset(edited);
                    const auto livePath=directory+"/beta-live-profile.txt";
                    if((action==705&&(!frame_settings::saveFile(livePath,edited)||!frame_settings::saveFile(path,edited)))||
                       !separation::save(pairPath,next)){
                        if(action==705){frame_settings::saveFile(livePath,profile);frame_settings::saveFile(path,profile);}
                        toast(chinese?cj("保存失败，保留原值。","保存に失敗しました。前の値を保持します。"):"Save failed. Settings retained.");
                        break;
                    }
                    if(action==705){profile=edited;++profileRevision;}
                    pairCfg=next;pairDraft={};
                    toast(action==705?(chinese?cj("已写入预设，可在精细调节直接修改死区。","プリセットを適用しました。詳細設定で変更できます。"):"Preset applied. Edit deadzones in Fine tuning."):
                        action==706?(chinese?cj("已启用实测修正。范围改变时仅使用基础校准。","測定値を適用。範囲変更後は基本調整のみ使用します。"):"Measured correction on. Changed ranges use basic calibration."):
                        (chinese?cj("分指修正已关闭，保留基础校准。","連動補正をオフにしました。基本調整は残ります。"):"Separation off. Basic calibration retained."));
                    break;
                }
                if(action==700){zeroDone=0;zeroCount=-1;zeroMiss.clear();quickPage=!quickPage;dirty=true;resetConfirmUntil.reset();buttons.clear();break;}
                if(action==701){
                    pairStep=-1;
                    if(batchPrepareUntil)batchPrepareUntil=false;
                    if(fullTouchAt)fullTouchAt=false;
                    thumbCapture=0;thumbDone=0;toast(chinese?cj("本次校准已取消，保留原值。","測定をキャンセルしました。前の値を保持します。"):"Calibration cancelled. Previous settings kept.");break;
                }
                std::cout<<"SettingsUI: click action="<<action<<'\n'<<std::flush;
#ifdef FRAME_UI_ALL_FINGERS_BETA
#ifdef FRAME_COMPAT_OBSERVATION_UI

#endif
                #ifdef FRAME_CURL
                if(action>=600&&action<620){
                    const int side=(action-600)/10,op=action%10;
                    auto next=zoneCfg;auto& z=next[side];
                    if(op==6)z.enabled=!z.enabled;
                    else if(op==7)z.centre=live_meter::origin;
                    else if(op<6){int& d=z.centre[op/2];d=std::clamp(d+(op%2?1:-1),-25,25);}
                    if(live_meter::saveZones(zonePath,next)){
                        zoneCfg=next;
                        message=chinese?cj("已保存偏移。0 mm 对应拇指托 −16、摇杆 −2、按键区 +25 mm。","オフセットを保存しました。ゼロ点はレスト −16、スティック −2、ボタン +25 mm です。"):"Offset saved. Zero = rest −16, stick −2, keys +25 mm.";
                    if(op==6)toast(z.enabled?(chinese?cj("拇指空间估算已开启","親指の位置推定をオンにしました"):"Thumb space enabled"):(chinese?cj("拇指空间估算已关闭，仅保留屈伸","位置推定をオフにしました。曲げ伸ばしのみです"):"Thumb space off. Curl only."));
                    }else message=chinese?cj("接触区位置保存失败。","位置の保存に失敗しました。"):"Could not save zone centres.";
                    dirty=true;break;
                }
                if(action>=500&&action<520){
                    const int side=(action-500)/10,op=action%10;
                    if(thumbCapture||batchPrepareUntil||fullTouchAt||!pendingLearnId.empty()){
                        if(thumbCapture==(1<<side)&&op>=4&&op<=5){thumbCapture=0;message=chinese?cj("采样已取消。","測定をキャンセルしました。"):"Cancelled.";}
                        else message=chinese?cj("请等待当前校准结束。","測定完了までお待ちください。"):"Wait for calibration to finish.";
                    }else if(op==4||op==5){
                        if(!batchReady()||live[side*16+1]<0)message=chinese?cj("请开启补偿并等待拇指输入。","補正をオンにして親指の入力を待ってください。"):"Enable correction and wait for thumb input.";
                        else{
                            startThumb(1<<side,op==5,heartbeatNow+std::chrono::seconds(2));
                            message=chinese?cj("2 秒后开始采样，保持 1.5 秒。","2 秒後に測定します。1.5 秒間保持します。"):"Sampling starts in 2 s. Hold for 1.5 s.";
                        }
                    }else{
                        auto cfg=thumbs;auto& w=cfg[side];
                        if(op==0)w.enabled=!w.enabled;
                        else if(op==1)w={};
                        else{
                            if(op==2||op==3)w.low=std::clamp(w.low+(op==2?-10:10),0,std::min(900,w.high-50));
                            if(op==6||op==7)w.high=std::clamp(w.high+(op==6?-10:10),std::max(250,w.low+50),1000);
                            if(op==8)w.low=std::clamp(int(std::lround((x-buttonX)*100./buttonWidth))*10,0,std::min(900,w.high-50));
                            w.enabled=1;
                        }
                        if(!saveThumbs(cfg))toast(chinese?cj("拇指设置保存失败。","親指の設定を保存できません。"):"Thumb save failed.");
                        else if(op==6||op==7)toast(missName(5*side)+(chinese?cj("满触阈值 ","の最大入力値 "):" max ")+std::to_string((w.high+5)/10)+(chinese?cj("% · 调低更容易满弯，调高需要更深接触。","% · 下げると軽く触れるだけで曲がり切ります。"):"% · Lower for an easier full curl. Raise for deeper contact."));
                        else if(op==0)toast(missName(5*side)+(w.enabled?(chinese?cj("补偿已开启","の補正オン"):" correction on"):(chinese?cj("补偿已关闭","の補正オフ"):" correction off")));
                        else toast(chinese?cj("已更新拇指设置。","親指の設定を更新しました。"):"Thumb settings saved.");
                    }
                    dirty=true;break;
                }
                if(thumbCapture&&thumbCapture!=3&&action!=102&&action!=106){
                    message=chinese?cj("请先完成或取消拇指采样。","先に親指の測定を完了またはキャンセルしてください。"):"Finish or cancel thumb capture first.";
                    dirty=true;break;
                }
                if((action>=401&&action<=404)||action==708){
                    int wanted=action==708?13:curlMode;
                    if(action==401)wanted=(curlMode&~3)|((1+(curlMode&3))%3);
                    if(action==402)wanted^=4;
                    if(action==403)wanted^=8;
                    if(action==404)wanted=0;
                    const auto tmp=modePath+".tmp";
                    std::ofstream mf(tmp);mf<<wanted<<'\n';mf.close();
                    if(mf&&std::rename(tmp.c_str(),modePath.c_str())==0){
                      curlMode=wanted;
                      std::string label;
                      if(action==401)label=std::string(chinese?cj("食指和中指  ·  ","人差し指と中指 · "):"Index and middle  ·  ")+((wanted&3)==1?(chinese?cj("纯电容","静電容量"):"Capacitive"):(wanted&3)==2?(chinese?cj("混合","混合"):"Hybrid"):(chinese?cj("原生","標準"):"Native"));
                      if(action==402)label=(wanted&4)?(chinese?cj("无名指和小拇指已使用电容映射","薬指と小指を静電容量モードにしました"):"Ring and pinky use capacitive mapping"):(chinese?cj("无名指和小拇指已恢复原生","薬指と小指を標準に戻しました"):"Ring and pinky returned to native");
                      if(action==403)label=(wanted&8)?(chinese?cj("已开启拇指电容估算","親指の推定をオンにしました"):"Thumb estimation on"):(chinese?cj("拇指已恢复原生","親指を標準に戻しました"):"Thumb estimation off");
                      if(action==708)label=chinese?cj("已选择五指纯电容模式。","全指を静電容量モードにしました。"):"All fingers set to capacitive.";
                      if(action==404)label=chinese?cj("手骨已恢复原生，保留校准设置","標準の手に戻しました。調整結果は保持されます"):"Native skeleton selected. Calibration retained.";
                      toast(label);
                    }else message=chinese?cj("手骨模式保存失败。","モードを保存できません。"):"Unable to save skeleton mode.";
                    dirty=true;break;
                }
#endif
                if(action==106){
                    const char* next=japanese?"zh":chinese?"en":"ja";
                    if(saveLanguage(languagePath,next)){
                        japanese=std::string_view(next)=="ja";chinese=std::string_view(next)!="en";
                        cairo_select_font_face(cleanup.cr,japanese?"Noto Sans CJK JP":"Noto Sans CJK SC",CAIRO_FONT_SLANT_NORMAL,CAIRO_FONT_WEIGHT_NORMAL);
                        zeroMiss.clear();fullMiss.clear();zeroCount=fullCount=-1;
                        toast(localized("Language preference saved."));
                    }
                    else message="Could not save language preference.";
                    dirty=true;break;
                }
                if(action==105){
                    auto apps=vr::VRApplications();bool desired=!apps->GetApplicationAutoLaunch(overlayKey);
                    auto result=apps->SetApplicationAutoLaunch(overlayKey,desired);
                    autoLaunch=apps->GetApplicationAutoLaunch(overlayKey);
                    message=result==vr::VRApplicationError_None&&autoLaunch==desired?"SteamVR auto-start preference saved.":"Auto-start setting failed. App registration is required.";
                    if(result==vr::VRApplicationError_None&&autoLaunch==desired)toast(autoLaunch?(chinese?cj("随 SteamVR 启动已开启","自動起動をオンにしました"):"Auto-start enabled"):(chinese?cj("随 SteamVR 启动已关闭","自動起動をオフにしました"):"Auto-start disabled"));
                    dirty=true;break;
                }
                if(!pendingLearnId.empty()&&(action<32||action==100||(action>=200&&action<=208)||(action>=300&&action<308))){
                    message=chinese?cj("校准正在进行，请保持手指伸直。","調整中です。指を伸ばしたままにしてください。"):"Calibration in progress. Keep your fingers straight.";
                    dirty=true;break;
                }
                if(action==210){
                    if(!pendingLearnId.empty()||batchPrepareUntil||fullTouchAt){
                        message=chinese?cj("请等待当前校准结束。","測定完了までお待ちください。"):"Wait until calibration finishes.";
                    }else if(resetConfirmUntil){
                        resetConfirmUntil.reset();
                        auto cleared=profile;
                        const auto reset=static_cast<uint64_t>(std::chrono::system_clock::now().time_since_epoch().count());
                        cleared.baselineReset=reset==profile.baselineReset?reset+1:reset;
                        for(auto& finger:cleared.fingers){
                            finger.dynamic=false;finger.threshold=0.;finger.fullTouch=1.;
                        }
                        frame_settings::resetIndexCurl(cleared);
                        separation::preset(cleared);
                        const auto live=directory+"/beta-live-profile.txt";
                        if(frame_settings::saveFile(live,cleared)&&frame_settings::saveFile(path,cleared)){
                            profile=cleared;++profileRevision;batchResult.reset();thumbDone=0;zeroCount=fullCount=-1;zeroMiss.clear();fullMiss.clear();
                            if(!separation::save(pairPath,{})){message=chinese?cj("八指已重置，分指设置重置失败。","8 本をリセットしましたが、連動補正のリセットに失敗しました。"):"Separation reset failed.";dirty=true;break;}
                            pairCfg={};pairDraft={};
                            if(!saveThumbs({})){message=chinese?cj("八指已重置，拇指重置失败。","8 本をリセットしましたが、親指のリセットに失敗しました。"):"Thumb reset failed.";dirty=true;break;}
                            message=chinese?cj("已重置。食指死区 20%，无名指和小指 25%。","リセット完了。人差し指は 20%、薬指と小指は 25% です。"):
                                "Reset. Index deadzone 20%, ring and pinky 25%.";
                        }else{
                            frame_settings::saveFile(live,profile);
                            message=chinese?cj("清空失败，已保留原设置。","リセットに失敗しました。前の値を保持します。"):"Reset failed. Previous settings kept.";
                        }
                    }else{
                        resetConfirmUntil=heartbeatNow+std::chrono::seconds(5);
                        message=chinese?cj("再次点击将清空十指校准和分指结果。","再度押すと全指の調整と連動の測定値を消去します。"):
                            "Click again to clear all calibration and ring/pinky measurements.";
                    }
                    dirty=true;break;
                }
                if(action>=220&&action<228){
                    int row=action-220;
                    if(!profile.requested||!betaStatus.on||!(betaStatus.witnessed&(1u<<row))||compatVerdict!="active"){
                        toast(chinese?cj("请先开启补偿，等待手柄输入。","まず補正をオンにして入力を待ってください。"):"Enable correction and wait for controllers.");
                    }else{
                        maxRow=row;thumbDone=0;fullTouchSamples[row].clear();
                        fullTouchAt=true;fullDeadline=heartbeatNow+std::chrono::seconds(2);dirty=true;
                    }
                    break;
                }
                if(action==209){
                    if(fullTouchAt){
                        fullTouchAt=false;thumbCapture=0;thumbDone=0;
                        message=chinese?cj("满触校准已取消。","最大値の測定をキャンセルしました。"):"Full-touch calibration cancelled.";
                    }else if(fullTouchReady()&&batchReady()&&compatVerdict=="active"&&!batchPrepareUntil&&pendingLearnId.empty()){
                        maxRow=-1;for(auto& samples:fullTouchSamples)samples.clear();
                        fullTouchAt=true;fullDeadline=std::chrono::steady_clock::now()+std::chrono::seconds(2);startThumb(3,true,fullDeadline);
                    }else message=chinese?cj("请等待补偿就绪，或等当前校准结束。","補正の準備または測定の完了をお待ちください。"):"Wait for correction or calibration to become ready.";
                    dirty=true;break;
                }
                if(fullTouchAt&&(action<32||action==100||(action>=200&&action<=208)||(action>=300&&action<308))){
                    message=chinese?cj("满触校准进行中。","最大値を測定中です。"):"Full-touch calibration in progress.";
                    dirty=true;break;
                }
                if(action==208){
                    if(batchPrepareUntil){
                        batchPrepareUntil=false;
                        message=chinese?cj("全部校准已取消。","一括調整をキャンセルしました。"):"Batch calibration cancelled.";
                        dirty=true;break;
                    }
                    if(!batchReady()||compatVerdict!="active"){
                        message=chinese?cj("请连接两只手柄并开启补偿，等待输入验证。","両方のコントローラーを接続し、補正をオンにしてお待ちください。"):
                            "Connect both controllers, enable correction and wait for all eight fingers.";
                        dirty=true;break;
                    }
                    prepareSeconds=3;
                    batchDeadline=std::chrono::steady_clock::now()+std::chrono::seconds(prepareSeconds);batchPrepareUntil=true;
                    dirty=true;break;
                }
                if(batchPrepareUntil&&(action<32||action==100||(action>=200&&action<208)||(action>=300&&action<308))){
                    batchPrepareUntil=false;dirty=true;
                }
                if(action>=200&&action<208){
                    const auto row=static_cast<unsigned>(action-200);const auto& finger=profile.fingers[row];
                    if(!profile.requested||!finger.selected||!finger.dynamic)message="Turn correction ON and select this finger in DYNAMIC mode first.";
                    else{
                        batchResult.reset();
                        singleRow=int(row);singleStart=heartbeatNow;
                        pendingLearnId=requestBetaLearn(directory,row);
                        learnDeadline=std::chrono::steady_clock::now()+std::chrono::seconds(6);
                        message=pendingLearnId.empty()?"Learning request failed.":"Learning 1.5s: hold this finger EXTENDED. Then learning freezes.";
                    }
                    dirty=true;break;
                }
#endif
                if(action==103||action==104){
                    if(action==103&&(!brokerReady||trialPending)){
                        message=trialPending?"Trial pending. Use STOP; do not retry.":"Trial broker is offline. START is disabled.";dirty=true;break;
                    }
                    auto& entry=profile.fingers[3];
                    if(action==103&&(!entry.selected||entry.dynamic)){message="Select LEFT PINKY in MANUAL mode first.";dirty=true;break;}
                    auto id=requestTrial(directory,action==103,entry.threshold);
                    if(action==103&&!id.empty()){trialId=id;trialStatus="Requested; waiting for guarded broker";trialPending=true;}
                    message=id.empty()?"Request failed.":action==103?startMessage:"Stop requested; awaiting restoration acknowledgement.";
                    dirty=true;break;
                }
#ifdef FRAME_UI_ALL_FINGERS_BETA
                const auto priorProfile=profile;
                if(action>=300&&action<308){
                    auto& entry=profile.fingers[static_cast<unsigned>(action-300)];
                    entry.threshold=frame_correction::manualThreshold(std::round((x-buttonX)/buttonWidth*100.)/100.,entry.fullTouch);
                    entry.dynamic=false;
                    entry.selected=true;
                }else
#endif
                if(action==100)profile.requested=!profile.requested;
                else if(action==101){bool saved=frame_settings::saveFile(path,profile);message=saved?"Settings saved. Trial state is shown separately.":"Save failed; previous profile retained.";std::cout<<"SettingsUI: save="<<saved<<'\n'<<std::flush;dirty=true;break;}
                else if(panel::finger(action)){
                    auto& entry=profile.fingers[action/4];
                    switch(action%4){
                    case 0:entry.selected=!entry.selected;break;
                    case 1:
                        entry.dynamic=!entry.dynamic;
                        if(!entry.dynamic)entry.threshold=frame_correction::manualThreshold(entry.threshold,entry.fullTouch);
                        break;
                    case 2:case 3:{
                        double low=entry.threshold;
#ifdef FRAME_UI_ALL_FINGERS_BETA
                        if(entry.dynamic && touchSamples[action/4].cutoff>=0)low=touchSamples[action/4].cutoff/1000.;
#endif
                        entry.threshold=frame_correction::manualThreshold(low+(action%4==2?-.01:.01),entry.fullTouch);
                        entry.dynamic=false;entry.selected=true;
                        break;
                    }}
                }
                else break;
                ++profileRevision;
#ifdef FRAME_UI_ALL_FINGERS_BETA
                batchResult.reset();
                bool applied=frame_settings::saveFile(directory+"/beta-live-profile.txt",profile);
                bool saved=frame_settings::saveFile(path,profile);
                if(!applied||!saved){profile=priorProfile;frame_settings::saveFile(directory+"/beta-live-profile.txt",profile);frame_settings::saveFile(path,profile);++profileRevision;toast(chinese?cj("设置保存失败，请重试。","保存に失敗しました。再試行してください。"):"Save failed. Try again.");}
                else if(action==100)toast(profile.requested?(chinese?cj("已开启补偿设置，等待手柄就绪。","補正をオンにしました。入力待ちです。"):"Correction enabled. Waiting for input."):(chinese?cj("补偿已关闭，使用原始电容值。","補正をオフにしました。生の静電容量を使用します。"):"Correction off. Raw input selected."));
                else if(action<32){unsigned j=unsigned(action)/4;const auto& f=profile.fingers[j];
                    std::string v=action%4==0?(f.selected?(chinese?cj("补偿已启用","補正オン"):"enabled"):(chinese?cj("补偿已停用","補正オフ"):"disabled")):action%4==1?(f.dynamic?(chinese?cj("学习模式","学習モード"):"learning mode"):(chinese?cj("手动模式","手動モード"):"manual mode")):(chinese?cj("已保存手动死区","手動の不感帯を保存"):"manual deadzone saved");
                    toast(missName(j/4*5+1+j%4)+"  ·  "+v);}
                else {toast(chinese?cj("死区已保存。","不感帯を保存しました。"):"Deadzone saved.");}
                dirty=true;break;
#endif
                message="Unsaved settings. Trial state is shown separately.";dirty=true;break;
            }
        }
        #ifdef FRAME_CURL
        if(std::chrono::steady_clock::now()>=nextThumb){
            nextThumb=std::chrono::steady_clock::now()+std::chrono::milliseconds(180);
            int ok=0,l=-1,r=-1,v=0,requestedMode=0;
            std::ifstream requestFile(modePath);
            if((requestFile>>requestedMode)&&requestedMode>=0&&requestedMode<=30&&(requestedMode&3)!=3&&(requestedMode&15)!=curlMode){
                curlMode=requestedMode&15;dirty=true;
            }
            std::ifstream tf(directory+"/thumb.txt");std::error_code ec;
            auto stamp=std::filesystem::last_write_time(directory+"/thumb.txt",ec);
            if(ec||decltype(stamp)::clock::now()-stamp>std::chrono::seconds(2)||!(tf>>ok>>l>>r>>v)){ok=0;l=r=-1;}
            if(ok!=readyCurl||actualMode!=v)dirty=true;
            readyCurl=ok;actualMode=v;
        }
#endif
        if(previousMessage!=message){previousMessage=message;noticeUntil=heartbeatNow+std::chrono::seconds(5);dirty=true;}
        if(noticeUntil!=guide::Time{}&&heartbeatNow>=noticeUntil){noticeUntil={};dirty=true;}
        const bool notifying=heartbeatNow<noticeUntil;
        const bool calibrationBusy=pairStep>=0||thumbCapture||fullTouchAt||batchPrepareUntil||!pendingLearnId.empty();
        const bool prep=(fullTouchAt&&heartbeatNow<fullDeadline)||(pairStep>=0&&heartbeatNow<pairAt)||bool(batchPrepareUntil)||(thumbCapture&&heartbeatNow<thumbAt);
        const auto captureAt=fullTouchAt?fullDeadline:pairStep>=0?pairAt:batchPrepareUntil?batchDeadline:thumbCapture?thumbAt:batchLearning?batchStarted:singleStart;
        const auto phase=guide::progress(heartbeatNow,captureAt,calibrationBusy,prep,batchPrepareUntil?3000.:2000.);
        if(calibrationBusy!=wasBusy){dirty=true;wasBusy=calibrationBusy;}
        if(calibrationBusy){partialDirty=false;if(heartbeatNow>=nextProgress){dirty=true;nextProgress=heartbeatNow+std::chrono::milliseconds(90);}}
        if(!running)break;
        const bool restoring=wake.hidden&&wake.poll(heartbeatNow);
        if(restoring){dirty=true;iconReady=false;}
        if((!wake.hidden||restoring)&&(dirty||partialDirty)&&(meterVisible||!iconReady)){
            const bool onlyMeters=partialDirty&&!dirty&&iconReady;
            auto cr=cleanup.cr;cairo_save(cr);
            if(!onlyMeters){cairo_set_source_rgb(cr,.047,.075,.106);cairo_paint(cr);buttons.clear();}
            const auto suffix=" ("+std::to_string(exitMenu.countdown)+")";
            const auto backgroundText=std::string(chinese?cj("后台运行","バックグラウンド"):"Background");
            const auto quitText=std::string(chinese?cj("退出应用","アプリを終了"):"Quit app");
            if(pairPage){
#include "separation-panel.inc"
            }else if(quickPage){
#include "quick-panel.inc"
            }else{
            if(!onlyMeters){
            guide::action(cr,buttons,700,24,24,210,48,chinese?cj("返回快速校准","簡単設定に戻る"):"Quick setup");
            guide::fit(cr,248,56,122,25,chinese?cj("精细调节","詳細設定"):"Fine tuning");
            if(curlMode&7)guide::fit(cr,382,54,182,19,chinese?cj("四指 · 自动选择","4 指 · 自動選択"):"Fingers · Auto",.43,.91,.78,true);

            }
            auto button=[&](double x,double y,double w,int action,const std::string& label){
                const double h=action>=500?35.:action<32||(action>=200&&action<208)||(action>=220&&action<228)?37.:48.;
                // Hit testing uses the same device coordinates as the Cairo draw call.
                double hitX=x,hitY=y,hitW=w,hitH=h;
                cairo_user_to_device(cr,&hitX,&hitY);
                cairo_user_to_device_distance(cr,&hitW,&hitH);
                buttons.push_back({hitX,hitY,hitW,hitH,action,label});
                bool disabled=action==103&&(!brokerReady||trialPending);
#ifdef FRAME_UI_ALL_FINGERS_BETA
                disabled|=(action==208&&(!betaStatus.on||!betaStatus.witnessed))||
                    (!pendingLearnId.empty()&&(action<32||action==100||(action>=200&&action<=208)));
#endif
                const double radius=8;
                cairo_new_sub_path(cr);
                cairo_arc(cr,x+w-radius,y+radius,radius,-1.570796,0);
                cairo_arc(cr,x+w-radius,y+h-radius,radius,0,1.570796);
                cairo_arc(cr,x+radius,y+h-radius,radius,1.570796,3.141593);
                cairo_arc(cr,x+radius,y+radius,radius,3.141593,4.712389);
                cairo_close_path(cr);
                if(disabled)cairo_set_source_rgb(cr,.12,.15,.19);
                #ifdef FRAME_CURL
                else if(((action==606||action==616)&&zoneCfg[(action-600)/10].enabled)||(action==401&&(effectiveMode()&3))||(action==402&&(effectiveMode()&4))||(action==403&&(curlMode&8)))cairo_set_source_rgb(cr,.04,.36,.33);
#endif
                else if(action==208)cairo_set_source_rgb(cr,.08,.38,.32);
#ifdef FRAME_UI_ALL_FINGERS_BETA
                else if(action==panel::background)cairo_set_source_rgb(cr,.08,.33,.28);
                else if(action==panel::quit)cairo_set_source_rgb(cr,.24,.15,.18);
#endif
                else cairo_set_source_rgb(cr,.14,.22,.31);
                cairo_fill(cr);
                guide::fit(cr,x+4,y+h/2+7,w-8,action==208?22:18,localized(label),.94,.96,1.,true);
            };
#ifdef FRAME_UI_ALL_FINGERS_BETA
            if(!onlyMeters){
            const auto batchLabel=batchPrepareUntil?
                (chinese?cj("准备 ","準備 "):"Get ready ")+std::to_string(prepareSeconds)+(chinese?cj(" 秒 · 点此取消"," 秒 · キャンセル"):" s · Cancel"):
                batchLearning?(chinese?cj("正在校准…","調整中…"):"Calibrating…"):(chinese?cj("十指归零","全指のゼロ点"):"Zero all fingers");
            button(820,24,350,208,batchLabel);
            const auto fullLabel=fullTouchAt?(heartbeatNow<fullDeadline?
                (chinese?cj("现在握紧 · 取消","握る · キャンセル"):"Grip now · Cancel"):(chinese?cj("保持握紧…","握ったまま…"):"Keep gripping…")):
                (chinese?cj("十指满触","全指の最大値"):"Full touch · All");
            button(578,24,223,209,fullLabel);
            guide::fit(cr,820,96,348,16,batchPrepareUntil?(chinese?cj("松开扳机，拇指离开手柄","トリガーと親指を離す"):"Lift thumbs and release triggers"):
                (chinese?cj("归零准备 3 秒，采样 1.5 秒","ゼロ点は準備 3 秒、測定 1.5 秒"):"Zero · Prepare 3 s, hold 1.5 s"));
#endif
#ifdef FRAME_UI_ALL_FINGERS_BETA
            }
            const auto percent=[](int v){return v<0?std::string("—"):std::to_string((v+5)/10)+"%";};
            for(unsigned side=0;side<2;++side){
                const double x=16+side*590,bx=x+221;
                if(!onlyMeters){
                    cairo_set_source_rgb(cr,.073,.103,.146);
                    cairo_rectangle(cr,x,108,578,542);cairo_fill(cr);
                    text(cr,x+14,140,24,side?"RIGHT":"LEFT");
                    guide::fit(cr,x+14,171,182,18,chinese?cj("拇指满触阈值","親指の最大入力値"):"Thumb max threshold",.87,.91,.97);
                    const auto& t=thumbs[side];
                    button(x+14,187,45,506+side*10,"−");
                    button(x+150,187,45,507+side*10,"+");
                    guide::fit(cr,x+63,211,82,22,percent(t.high),1.,.65,.58,true);

                }
                // Keep joint estimates separate from the raw capacitive bars.
                const int j=62+5*side;
                if(onlyMeters){cairo_set_source_rgb(cr,.073,.103,.146);cairo_rectangle(cr,x+112,111,463,35);cairo_fill(cr);}
                const auto ip=live[j+3],spread=live[j+4];
                auto name=chinese?cj("拇指末节","親指先"):"Thumb IP";
                guide::fit(cr,x+116,137,126,16,std::string(name)+" "+percent(ip),.38,.94,.78);
                guide::fit(cr,x+246,137,108,16,std::string(chinese?cj("扳机","トリガー"):"Trigger")+" "+percent(live[72+side]),.48,.78,1.);
                guide::fit(cr,x+357,137,104,16,std::string(chinese?cj("肩键","肩ボタン"):"Bumper")+" "+percent(live[j+2]),.48,.78,1.);
                guide::fit(cr,x+466,137,105,16,std::string(chinese?cj("开合","指の開き"):"Spread")+" "+(spread<0?"—":std::string(spread>500?"+":"")+std::to_string(int(std::lround((spread-500)/5.)))+"%"),.38,.94,.78);
                const int zid=600+int(side)*10;
                const auto& z=zoneCfg[side];
                const auto offsetLabel=[](int a){return std::string(a>0?"+":"")+std::to_string(a)+" mm";};
                const char* namesCN[]={cj("拇指托","レスト"),cj("摇杆","スティック"),cj("按键区","ボタン")};
                const char* namesEN[]={"Rest","Stick","Keys"};
                for(unsigned j=0;j<3;++j){
                    const int cap=live[32+4*side+j];
                    const double yy=252+j*100;
                    if(onlyMeters){cairo_set_source_rgb(cr,.073,.103,.146);cairo_rectangle(cr,x+7,yy-3,109,49);cairo_fill(cr);}
                    guide::fit(cr,x+12,yy+13,54,15,chinese?namesCN[j]:namesEN[j],.78,.88,.99);
                    text(cr,x+69,yy+13,14,percent(cap),.48,.79,1.);
                    cairo_set_source_rgb(cr,.125,.175,.222);cairo_rectangle(cr,x+12,yy+24,93,8);cairo_fill(cr);
                    cairo_set_source_rgb(cr,.36,.76,.99);cairo_rectangle(cr,x+12,yy+24,93*std::max(cap,0)/1000.,8);cairo_fill(cr);
                    if(!onlyMeters){
                        button(x+12,yy+48,44,zid+int(2*j),"−");
                        text(cr,x+62,yy+72,16,offsetLabel(z.centre[j]-live_meter::origin[j]),.82,.76,1.);
                        button(x+148,yy+48,44,zid+int(2*j+1),"+");
                    }
                }
                if(onlyMeters){cairo_set_source_rgb(cr,.073,.103,.146);cairo_rectangle(cr,x+7,545,109,47);cairo_fill(cr);}
                const int lat=live[35+side*4],forward=live[40+side],contact=live[42+side];
                const double mirror=side?1.:-1.;
                const auto px=[&](double dx){return x+62+mirror*dx*1.80;};
                const auto py=[](double dy){return 568.-dy*2.1;};
                const double pads[3]={-8.,6.,1.};
                for(int j=0;j<3;++j){
                    double a=px(z.centre[j]),b=py(pads[j]);
                    if(j==0)cairo_move_to(cr,a,b);else cairo_line_to(cr,a,b);
                }
                cairo_close_path(cr);cairo_set_line_width(cr,1.3);cairo_set_source_rgb(cr,.27,.47,.61);cairo_stroke(cr);
                for(int j=0;j<3;++j){
                    cairo_arc(cr,px(z.centre[j]),py(pads[j]),3.,0,6.283185);
                    cairo_set_source_rgb(cr,.47,.77,.99);cairo_fill(cr);
                }
                if(lat>=0&&forward>=0&&contact>=0){
                    cairo_arc(cr,px((lat-500)*.1),py((forward-500)*.1),2.8+contact*.003,0,6.283185);
                    cairo_set_source_rgba(cr,.29,.99,.66,.60+contact*.0004);if(contact>0)cairo_fill(cr);else {cairo_set_line_width(cr,1.6);cairo_stroke(cr);}
                }else text(cr,x+39,579,14,chinese?cj("悬空","非接触"):"Lifted",.8,.85,.91);
                if(!onlyMeters){
                    button(x+12,600,106,zid+6,z.enabled?(chinese?cj("空间开","位置オン"):"Space ON"):(chinese?cj("空间关","位置オフ"):"Space OFF"));
                    button(x+123,600,70,zid+7,chinese?cj("复位","初期化"):"Reset");
                }
                for(unsigned finger=0;finger<5;++finger){
                    const bool thumb=finger==0;
                    const auto row=side*4+(thumb?0:finger-1);
                    const auto& entry=profile.fingers[row];
                    const auto& w=thumbs[side];const double y=148+finger*100;
                    const auto offset=side*16+1+finger*3;
                    const int raw=live[offset],mapped=live[offset+1];
                    const bool selected=thumb?w.enabled!=0:entry.selected;
                    const int baseLow=thumb?w.low:entry.dynamic?touchSamples[row].cutoff:static_cast<int>(std::lround(entry.threshold*1000));
                    const int effective=finger>=3?live[58+2*side+finger-3]:-1;
                    const int low=effective>=0?effective:baseLow;
                    const int high=thumb?w.high:static_cast<int>(std::lround(
                        frame_correction::fullTouchEndpoint(std::max(0,baseLow)/1000.,entry.fullTouch)*1000));
                    const double length=338,bar=y+32,rawHeight=10,outTop=bar+13,outHeight=7;
                    if(onlyMeters){
                        cairo_set_source_rgb(cr,.073,.103,.146);
                        cairo_rectangle(cr,bx+64,y+13,278,19);cairo_fill(cr);
                        cairo_rectangle(cr,bx-3,y+32,346,22);cairo_fill(cr);
                    }else{
                        guide::fit(cr,bx,y+25,61,18,thumb?(chinese?cj("拇指","親指"):"Thumb"):localized(fingers[finger-1]));
                    }
                    auto field=[&](int col,const char* title,const std::string& value,double r,double g,double b){
                        double left=bx+66+68*col;
                        if(!onlyMeters)guide::fit(cr,left,y+10,65,15,title,r,g,b,true);
                        guide::fit(cr,left,y+28,65,16,value,r,g,b,true);
                    };
                    const bool usingNative=!thumb&&raw<0&&mapped>=0;
                    field(0,chinese?cj("原始","入力"):"Raw",usingNative?(chinese?cj("原生","標準"):"Native"):percent(raw),.48,.78,1.);
                    field(1,chinese?cj("输出","出力"):"Out",percent(mapped),.37,.91,.66);
                    field(2,chinese?cj("死区","閾値"):"Dead",selected?percent(low):(chinese?cj("关","オフ"):"Off"),1.,.77,.37);
                    field(3,chinese?cj("满触","最大"):"Max",percent(high),1.,.53,.53);
                    // Same 0–100% width, two independent tracks. Thresholds and the
                    // clickable area belong exclusively to the raw (upper) track.
                    cairo_set_source_rgb(cr,.125,.175,.222);
                    cairo_rectangle(cr,bx,bar,length,rawHeight);cairo_fill(cr);
                    if(raw>0){
                        cairo_set_source_rgb(cr,.26,.70,.98);
                        cairo_rectangle(cr,bx,bar,length*raw/1000.,rawHeight);cairo_fill(cr);
                    }
                    const auto mark=[&](int pos,double red,double green,double blue){
                        if(pos<0||pos>1000)return;
                        const double xx=std::clamp(std::round(length*pos/1000.)-1.,0.,length-3.);
                        cairo_set_source_rgb(cr,red,green,blue);
                        cairo_rectangle(cr,bx+xx,bar,3,rawHeight);cairo_fill(cr);
                    };
                    if(selected&&effective>=0&&low!=baseLow)mark(baseLow,.62,.68,.75);
                    if(selected)mark(low,1.,.77,.37);
                    mark(high,1.,.37,.43);
                    cairo_set_source_rgb(cr,.105,.196,.193);
                    cairo_rectangle(cr,bx,outTop,length,outHeight);cairo_fill(cr);
                    if(mapped>0){
                        cairo_set_source_rgb(cr,.33,.88,.64);
                        cairo_rectangle(cr,bx,outTop,length*mapped/1000.,outHeight);cairo_fill(cr);
                    }
                    if(thumb){
                        if(!onlyMeters){
                            const int id=500+side*10;
                            buttons.push_back({bx,bar-3,length,rawHeight+5,id+8,""});
                            button(bx,y+56,57,id,w.enabled?(chinese?cj("启用","有効"):"On"):(chinese?cj("停用","無効"):"Off"));
                            button(bx+63,y+56,38,id+2,"−");button(bx+107,y+56,38,id+3,"+");
                            button(bx+151,y+56,60,id+4,chinese?cj("归零","ゼロ"):"Zero");
                            button(bx+217,y+56,60,id+5,chinese?cj("满触","最大"):"Max");
                            button(bx+283,y+56,55,id+1,chinese?cj("重置","初期化"):"RST");
                        }
                    }else if(!onlyMeters){
                        buttons.push_back({bx,bar-3,length,rawHeight+5,300+static_cast<int>(row),""});
                        button(bx,y+56,50,row*4,entry.selected?(chinese?cj("启用","有効"):"ON"):(chinese?cj("停用","無効"):"OFF"));
                        button(bx+55,y+56,65,row*4+1,entry.dynamic?(chinese?cj("动态","自動"):"AUTO"):(chinese?cj("手动","手動"):"MANUAL"));
                        button(bx+125,y+56,37,row*4+2,"−");button(bx+167,y+56,37,row*4+3,"+");
                        button(bx+274,y+56,64,220+static_cast<int>(row),chinese?cj("满触","最大"):"Max");
                        button(bx+209,y+56,60,200+static_cast<int>(row),batchResult&&entry.dynamic?((*batchResult&(1u<<row))?(chinese?cj("已校准","完了"):"DONE"):(chinese?cj("重试","再試行"):"RETRY")):"LEARN");
                    }
                }
            }
#else
            for(unsigned side=0;side<2;++side){
                double x=25+side*590;
                text(cr,x,135,25,side?"RIGHT":"LEFT");
                for(unsigned finger=0;finger<4;++finger){
                    unsigned row=side*4+finger;
                    auto& entry=profile.fingers[row];
                    double y=150+finger*105;
                    text(cr,x,y+20,21,fingers[finger]);
                    button(x,y+30,130,row*4,entry.selected?"SELECTED":"SELECT");
                    button(x+140,y+30,170,row*4+1,entry.dynamic?"DYNAMIC":"MANUAL");
                    button(x+320,y+30,70,row*4+2,"−");button(x+400,y+30,70,row*4+3,"+");
                }
            }
#endif
#ifdef FRAME_UI_ALL_FINGERS_BETA
#ifdef FRAME_COMPAT_OBSERVATION_UI
            if(!onlyMeters){
            cairo_translate(cr,0,80);
            if(thumbCapture){
                const int remain=std::max(0,int(std::chrono::ceil<std::chrono::seconds>(thumbAt-heartbeatNow).count()));
                const auto hint=thumbFull?(chinese?cj("拇指贴紧常用触摸区","親指で普段の位置に触れる"):"Rest thumbs on the preferred pad"):(chinese?cj("伸直手指，拇指离开触摸区","指を伸ばし、親指を離す"):"Extend fingers and lift thumbs clear");
                text(cr,25,603,20,std::string(hint)+(remain?"   "+std::to_string(remain)+" s":(chinese?cj("   采样中，请保持","   測定中、保持"):"   Sampling, hold still")),.45,.91,.73);
            }else if(compatVerdict=="observing")
                text(cr,25,600,18,chinese?cj("正在验证输入（补偿关闭）","入力を確認中（補正オフ）"):"Checking input route automatically (correction OFF)");
            else
#endif
            text(cr,25,607,19,batchLearning?
                (batchPhase?(chinese?cj("采样结束，正在读取结果。","測定終了。結果を確認中です。"):"Sampling finished. Reading results."):
                            (chinese?cj("正在同时采样，保持十指伸直。","全指を伸ばしたままにしてください。"):"Sampling all ten fingers. Keep them open.")):
                (chinese?cj("拇指按校准值连续弯曲，悬空保持横向位置。0 mm 表示各区默认基准。","親指は調整値に合わせて曲がり、浮かせても横位置を保持。0 mm は各エリアの基準です。"):"Thumb curl follows calibration. Lifting keeps the last side position. Zero is the pad default."));
            button(25,630,365,100,profile.requested?"CORRECTION: ON (click to turn OFF)":"CORRECTION: OFF (click to turn ON)");
#else
            text(cr,25,600,18,trialDescription);
            button(25,625,540,100,profile.requested?"STARTUP PREFERENCE: ON (not active)":"STARTUP PREFERENCE: OFF");
#endif
#ifdef FRAME_UI_ALL_FINGERS_BETA
            button(403,630,290,105,autoLaunch?"STEAMVR AUTO-START: ON":"STEAMVR AUTO-START: OFF");
            if(exitMenu.until){
                button(706,630,226,panel::background,backgroundText+suffix);
                button(944,630,226,panel::quit,quitText+suffix);
            }else{
                button(706,630,270,106,"中文 / EN / 日本語");
                button(989,630,181,panel::ask,quitText);
            }
            cairo_set_source_rgb(cr,.073,.103,.146);
            cairo_rectangle(cr,16,710,1178,133);cairo_fill(cr);
            #ifdef FRAME_CURL
            cairo_set_source_rgb(cr,.078,.137,.176);cairo_rectangle(cr,16,852,1178,176);cairo_fill(cr);
            text(cr,34,889,24,chinese?cj("连续手骨","手の動き"):"Continuous curl");

            text(cr,295,887,18,profile.requested?(chinese?cj("补偿开启 · 使用各指校准设置","補正オン · 各指の設定を使用"):"Correction on · per-finger settings"):(chinese?cj("补偿关闭 · 原始值直通","補正オフ · 入力をそのまま使用"):"Correction off · raw input"));
            text(cr,782,887,18,!curlMode?(chinese?cj("使用原生手骨","標準の手"):"Native skeleton"):
              !readyCurl||actualMode!=effectiveMode()?(chinese?cj("等待手柄或验证","入力または検証待ち"):"Waiting for input or validation"):(chinese?cj("映射运行中","マッピング中"):"Mapping active"));
            const auto style=(curlMode&3)==1?(chinese?cj("纯电容","静電容量"):"Capacitive"):(curlMode&3)==2?(chinese?cj("混合","混合"):"Hybrid"):(chinese?cj("原生","標準"):"Native");
            button(33,910,329,401,std::string(chinese?cj("食指和中指  ·  ","人差し指と中指 · "):"Index + middle  ·  ")+style);
            button(374,910,308,402,(curlMode&4)?(chinese?cj("无名指和小指  ·  电容","薬指と小指 · 静電容量"):"Ring + pinky  ·  Caps"):(chinese?cj("无名指和小指  ·  原生","薬指と小指 · 標準"):"Ring + pinky  ·  Native"));
            button(694,910,258,403,(curlMode&8)?(chinese?cj("拇指  ·  电容估算","親指 · 推定"):"Thumb  ·  Estimated"):(chinese?cj("拇指  ·  原生","親指 · 標準"):"Thumb  ·  Native"));
            button(965,910,203,404,chinese?cj("恢复原生手骨","標準の手に戻す"):"Reset skeleton");
#endif
            button(865,742,305,210,resetConfirmUntil?(chinese?cj("确认清空","消去を確定"):"Confirm reset"):
                (chinese?cj("清空死区和满触","不感帯と最大値を消去"):"Reset deadzones and full touch"));
#ifdef FRAME_COMPAT_OBSERVATION_UI
            if(waitingReferences)text(cr,25,765,20,chinese?cj("正在获取参考姿态，暂用原生手骨。无需重装。","基準姿勢を取得中です。標準入力で自動再試行します。"):"Waiting for reference poses. Using native input and retrying.");
            else if(compatVerdict=="waiting")text(cr,25,765,20,chinese?cj("等待手柄连接和输入（补偿关闭）","入力待ち（補正オフ）"):"Waiting for controller inputs (correction OFF)");
            else if(compatVerdict=="observing")text(cr,25,765,20,chinese?cj("等待正常输入（补偿关闭）","通常入力を待機中（補正オフ）"):"Waiting for normal input; no preparation needed (correction OFF)");
            else if(compatVerdict=="verified")text(cr,25,765,20,chinese?cj("输入已验证，将按补偿设置运行","入力確認済み。補正設定に従います"):"Input route verified: following correction setting");
            else if(compatVerdict=="active")text(cr,25,765,20,profile.requested?(chinese?cj("验证通过：补偿开启","確認済み · 補正オン"):"Structurally verified: correction ON"):(chinese?cj("验证通过：补偿关闭","確認済み · 補正オフ"):"Structurally verified: correction OFF"));
            else if(compatVerdict=="stopped")text(cr,25,765,20,chinese?cj("已停止补偿并恢复原始输入","補正停止 · 標準入力"):"Stopped: slot restored");
            else if(compatLine=="restart_required")text(cr,25,765,20,chinese?cj("未能确认复原，请重启 SteamVR","復元を確認できません。SteamVR を再起動してください"):"Restore unconfirmed: restart SteamVR");
            else if(compatLine=="Structural candidate; correction unavailable")text(cr,25,765,20,chinese?cj("结构验证通过，开启补偿后会自动验证输入","構造確認済み。補正をオンにすると入力を確認します"):"Structure passed: turn correction ON to verify");
            else if(!compatLine.empty())text(cr,25,765,20,(chinese?cj("不兼容：","非対応 "):"Unsupported: ")+compatLine);
            else
#endif
            text(cr,25,765,23,startupIssue=="RESTART_REQUIRED"?"Restart Frame to load the installed driver":startupIssue=="START_FAILED"?"Correction unavailable: see startup log":!betaStatus.valid?"Native status: DISCONNECTED":betaStatus.on?"Native status: ON":"Native status: OFF");
            if(notifying)guide::fit(cr,25,800,812,20,localized(message),.55,.95,.8);
            else guide::fit(cr,25,800,812,20,chinese?cj("食指蓝条取扳机和肩键的较大值。黄线为死区，红线为满触，绿条为输出。","人差し指の青はトリガーと肩ボタンの大きい方。黄は不感帯、赤は最大、緑は出力。"):"Index blue = higher of trigger and bumper. Yellow = deadzone, red = full touch, green = output.");
#else
            button(600,625,255,101,"SAVE SETTINGS");button(875,625,290,102,"CLOSE");
            button(25,700,540,103,trialButton);button(600,700,565,104,"STOP TRIAL");
            text(cr,25,790,20,"Trial: "+trialStatus+" / Broker: "+(brokerReady?"READY":"OFFLINE/BUSY"));text(cr,25,835,17,message);
#endif
            }
            if(!onlyMeters&&notifying&&!phase.busy){
                guide::box(cr,18,577,1164,49,9,.07,.24,.23);
                guide::fit(cr,33,610,1135,22,localized(message),1.,.94,.75);
            }
            }
            if(phase.busy){
                const bool isFull=bool(fullTouchAt)||(thumbCapture&&thumbFull);
                const bool isBatch=batchPrepareUntil||batchLearning||thumbCapture==3;
                std::string target=isFull?(chinese?cj("握紧校准  /  十指","握る / 全 10 本"):"Grip  /  ten fingers"):(chinese?cj("张手归零  /  十指","開く / 全 10 本"):"Open hand  /  ten fingers");
                if(!isBatch&&thumbCapture)target=missName(thumbCapture==1?0:5)+(isFull?(chinese?cj("  ·  满触","  ·  最大"):"  ·  Max"):(chinese?cj("  ·  归零","  ·  ゼロ"):"  ·  Zero"));
                else if(!isBatch&&singleRow>=0)target=missName(singleRow/4*5+1+singleRow%4)+(chinese?cj("  ·  伸直","  ·  伸ばす"):"  ·  Extend");
                if(fullTouchAt&&maxRow>=0)target=missName(maxRow/4*5+1+maxRow%4)+(chinese?cj("  ·  满触","  ·  最大"):"  ·  Max");
                if(pairStep>=0)target=pairStep?(chinese?cj("只弯小指","小指だけ曲げる"):"Pinky only"):(chinese?cj("只弯无名指","薬指だけ曲げる"):"Ring only");
                if(isFull&&pairStep<0&&(maxRow<0||maxRow%4>=2)&&fullTouchAt)
                    target+=chinese?cj("  ·  无名指稍靠上，小指稍靠下","  ·  薬指は少し上、小指は少し下"):"  ·  Ring slightly higher, pinky lower";
                guide::modal(cr,buttons,phase,chinese,isFull,target,(pairStep>=0||phase.preparing||fullTouchAt||(thumbCapture&&thumbCapture!=3&&!batchLearning))?701:-1,pairStep);
            }
            cairo_restore(cr);
            if(!onlyMeters&&!pairPage&&!phase.busy){
                guide::smoothingSlider(cr,chinese,smoothing,dragging==Slider::Smoothing);
                guide::smoothingSlider(cr,chinese,spreadAmount,dragging==Slider::Spread,true);
                guide::action(cr,buttons,713,807,finger_smoothing::spreadY-26,173,52,
                    spreadMode==1?(chinese?cj("仅食指","人差し指のみ"):"Index only"):
                    spreadMode==2?(chinese?cj("四指","親指以外"):"Four fingers"):
                                  (chinese?cj("全指","全指"):"All fingers"),2);
                guide::action(cr,buttons,712,992,finger_smoothing::spreadY-26,174,52,
                    spreadDz?(chinese?cj("食指死区 · 开","不感帯 オン"):"Deadzone On"):
                             (chinese?cj("食指死区 · 关","不感帯 オフ"):"Deadzone Off"),spreadDz?1:0);
            }
            const bool creating=!iconReady;
            auto& h=creating?cleanup.pending:static_cast<Handles&>(cleanup);
            bool ok=texture.update(cleanup.surface,onlyMeters,quickPage);
            if(!ok)tracePanel("texture-update",-1);
            if(ok&&creating)ok=createOverlay(h);
            if(ok){
                const auto rc=texture.submit(*overlay,h.main);
                if(creating||rc)tracePanel("submit",int(rc));
                ok=!rc;
            }
            if(ok&&creating){
                const auto icon=models/"hands-icon.png";
                std::error_code ec;
                auto rc=std::filesystem::is_regular_file(icon,ec)
                    ?overlay->SetOverlayFromFile(h.iconHandle,icon.c_str()):vr::VROverlayError_UnknownOverlay;
                if(rc)rc=submitIcon(*overlay,h.iconHandle);
                tracePanel("icon",int(rc));
                ok=!rc;
            }
            if(!ok){
                tracePanel("frame-failed",-1);
                h.release(*overlay);
                if(creating&&!restoring){std::cerr<<"Panel startup failed\n";return 1;}
                if(!wake.hidden)wake.hide();
                iconReady=false;show=false;buttons.clear();exitMenu.cancel();
                std::cerr<<"Panel submission failed; tracking remains active\n";
            }else{
                if(creating){
                    static_cast<Handles&>(cleanup)=h;h={};iconReady=true;
                    if(restoring){wake.restored();show=true;}
                }
                meterBus.painted(liveStamp);dirty=false;partialDirty=false;
            }
        }
        if(show&&iconReady&&!wake.hidden&&cleanup.main){overlay->ShowDashboard(overlayKey);waitingVisible=true;show=false;}
        std::this_thread::sleep_until(heartbeatNow+std::chrono::milliseconds(meterVisible?16:75));
    }
    if(dragging!=Slider::None)finishSlider();
    meterBus.visible(false);
    if(!trialId.empty())requestTrial(directory,false,profile.fingers[3].threshold);
    writeHeartbeat(directory,0,0,0,0);
    if(!snapshot.empty()&&cairo_surface_write_to_png(cleanup.surface,snapshot.c_str())!=CAIRO_STATUS_SUCCESS)return 1;
}
