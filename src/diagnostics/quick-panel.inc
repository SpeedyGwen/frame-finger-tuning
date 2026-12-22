// Draw only the changing tracks while the page is idle.
if(!onlyMeters){
    const bool ready=!waitingReferences&&batchReady()&&compatVerdict=="active";
    const bool rejected=compatVerdict=="rejected"||compatVerdict=="restore_failed";
    const bool needRestart=startupIssue=="RESTART_REQUIRED"||compatLine=="restart_required";
    const auto tr=[&](const char* zh,const char* en){return std::string(chinese?zh:en);};
    bool nativeActive=false;
    for(int side=0;side<2;side++)for(int i=1;i<=4;i++){
        const int n=side*16+1+i*3;
        nativeActive|=live[n]<0&&live[n+1]>=0;
    }
    const auto liveState=nativeActive?tr(cj("原生补位","標準入力を併用"),"Native fallback"):waitingReferences?tr(cj("等待参考姿态","基準姿勢を待機中"),"Waiting for poses"):needRestart?tr(cj("需要重启","再起動が必要"),"Restart needed"):rejected?tr(cj("使用原生输入","標準入力"),"Native input"):ready?tr(cj("输入就绪","入力準備完了"),"Input ready"):!profile.requested?tr(cj("补偿已关","補正オフ"),"Correction off"):tr(cj("等待输入","入力待ち"),"Waiting for input");
    guide::fit(cr,28,64,390,38,tr(cj("Frame 指尖调校","Frame 指の調整"),"Frame Finger Tuning")+"  v1.1.0");
    guide::fit(cr,435,60,226,22,liveState,ready?.41:1.,ready?.92:.81,ready?.74:.49);
    guide::action(cr,buttons,700,680,21,238,59,tr(cj("精细调节","詳細設定"),"Fine tuning"));
    guide::action(cr,buttons,106,938,21,235,59,"中文 / EN / 日本語");
    guide::box(cr,26,105,1148,126,18,.09,.145,.19);
    const auto hint=nativeActive?tr(cj("部分手指暂用原生弯曲。电容恢复后会自动切回。","一部の指は標準入力を使用中です。静電容量の入力が戻ると自動で切り替わります。"),"Using native curl where needed. Capacitive input resumes automatically."):waitingReferences?tr(cj("暂用原生手骨，正在后台重试。成功后自动切换，无需重装。","標準入力で再試行中です。取得後は自動で切り替わります。"),"Native hands for now. Mapping resumes automatically when ready."):needRestart?tr(cj("请重启头显 SteamVR，再打开调校面板。","ヘッドセットの SteamVR を再起動し、パネルを開き直してください。"),"Restart headset SteamVR and open this panel again."):rejected?tr(cj("当前接口无法接入，已保留原生输入。","接続できません。標準入力を使用中です。"),"Interface unavailable. Native input retained."):!profile.requested?tr(cj("打开补偿后，先伸直手指，再自然握紧。","補正をオンにし、指を伸ばしてから自然に握ってください。"),"Turn correction on, then open your hands and grip normally."):!ready?tr(cj("唤醒两只手柄，轻触再松开各个按键和握把。","両方のコントローラーを起動し、各ボタンとグリップに触れて離してください。"),"Wake both controllers. Touch and release the buttons and grips."):tr(cj("归零准备 3 秒，握紧准备 2 秒。每步保持 1.5 秒。","開く準備は 3 秒、握る準備は 2 秒。各 1.5 秒間保持します。"),"Prepare 3 s to open or 2 s to grip. Hold for 1.5 s.");
    if(curlMode&7)guide::fit(cr,412,153,435,22,tr(cj("四指自动选择 · 电容优先","4 指は自動選択 · 静電容量優先"),"Auto · capacitive first"),.43,.91,.78,true);
    guide::fit(cr,52,154,410,28,tr(cj("快速校准","簡単キャリブレーション"),"Quick calibration"));guide::fit(cr,52,201,794,21,hint,.72,.82,.89);
    guide::action(cr,buttons,100,871,134,274,66,profile.requested?tr(cj("补偿已开 · 点击关闭","補正オン · 押してオフ"),"Correction on · Turn off"):tr(cj("开启补偿","補正をオン"),"Enable correction"),profile.requested?2:1);
    for(int n=0;n<2;++n){
        const int x=26+n*584;const int count=n?fullCount:zeroCount;const bool done=count==10;
        guide::box(cr,x,252,564,247,18,.092,.137,.185);
        guide::fit(cr,x+25,301,360,28,n?tr(cj("02   握紧校准","02   握った位置"),"02   Grip"):tr(cj("01   张手归零","01   開いた位置"),"01   Open hand"));
        std::string score=count<0?tr(cj("未开始","未開始"),"Not started"):std::to_string(count)+" / "+"10"+tr(cj(" 指"," 本")," fingers");
        guide::fit(cr,x+388,298,150,20,score,done?.4:count<0?.66:1.,done?.91:.78,done?.76:count<0?.85:.47);
        guide::fit(cr,x+25,344,514,21,n?tr(cj("自然握住，无名指稍靠上，小指稍靠下。","自然に握り、薬指は少し上、小指は少し下に。"),"Grip naturally. Ring higher, pinky lower."):tr(cj("伸直十指，松开扳机，抬起拇指。","10 本の指を伸ばし、トリガーと親指を離します。"),"Extend all fingers. Release triggers. Lift thumbs."),.8,.87,.94);
        std::string missed=n?fullMiss:zeroMiss;
        guide::fit(cr,x+25,379,510,18,!missed.empty()?tr(cj("需重试  ","再試行  "),"Retry  ")+missed:n?tr(cj("十指轻贴，食指贴扳机，中指贴握把，不用力挤。","人差し指はトリガー、中指はグリップに軽く触れます。"),"Touch all ten pads lightly. Do not squeeze."):tr(cj("放松张手即可，不用反复动。重试只补测未通过的手指。","楽に開いたままにします。未完了の指だけ再測定します。"),"Hold still. Retry measures only missed fingers."),missed.empty()?.59:1.,.77,.68);
        const bool available=n?fullTouchReady()&&ready:ready;
        guide::action(cr,buttons,n?209:208,x+25,411,514,63,count>=0?(done?tr(cj("重新校准","再調整"),"Calibrate again"):n?tr(cj("重新采样","再試行"),"Retry"):tr(cj("补测未通过的手指","未完了の指を再測定"),"Retry missed fingers")):n?tr(cj("开始握紧校准","握った位置を測定"),"Calibrate grip"):tr(cj("开始张手归零","開いた位置を測定"),"Calibrate open hand"),!available?-1:((n==0&&zeroCount<0)||(n==1&&zeroCount>=0&&fullCount<0))?1:0);
    }
    if(notifying)guide::banner(cr,localized(message),guide::problem(localized(message)),877);
    else if(waitingReferences)guide::banner(cr,tr(cj("保持调校程序运行即可。可在电脑端点「查询版本」查看最新重试结果。","アプリを起動したままにしてください。PC の「版を確認」で再試行結果を表示できます。"),"Keep this app running. Use Check version on the PC to see the latest retry."),false,877);
    else guide::banner(cr,!curlMode?tr(cj("正在使用原生手骨。进入精细调节可开启电容映射。","標準の手を使用中です。詳細設定で静電容量モードを選べます。"),"Native skeleton. Choose a capacitive mode in Fine tuning."):!readyCurl?tr(cj("等待手骨映射就绪。可先检查手柄和补偿开关。","入力待ちです。コントローラーと補正の状態を確認してください。"),"Waiting for mapping. Check both controllers and correction."):actualMode==13?tr(cj("电容优先 · 无名指稍靠上，小指稍靠下。仍有跟动？点下方分指校准。","静電容量を優先。薬指は上、小指は下に。連動する場合は下の調整へ。"),"Auto · Ring higher, pinky lower. Still moving together? Calibrate below."):tr(cj("检查绿条是否跟随。点下方分指校准可开启五指纯电容。","緑のバーを確認してください。下の調整から全指を静電容量モードにできます。"),"Check the green bars. Enable all fingers under Calibrate ring & pinky."),false,877);
    if(exitMenu.until){
        guide::action(cr,buttons,panel::background,455,970,350,63,backgroundText+suffix,1);
        guide::action(cr,buttons,panel::quit,824,970,350,63,quitText+suffix,2);
    }else{
        guide::action(cr,buttons,panel::ask,910,970,264,63,quitText);
        guide::action(cr,buttons,702,455,970,436,63,tr(cj("分指校准  ·  无名指与小指","薬指と小指の連動を調整"),"Calibrate ring & pinky"));
    }
    guide::action(cr,buttons,105,26,970,410,63,autoLaunch?tr(cj("随 SteamVR 启动 · 已开","SteamVR と同時に起動 · オン"),"Auto-start · On"):tr(cj("随 SteamVR 启动 · 已关","SteamVR と同時に起動 · オフ"),"Auto-start · Off"),autoLaunch?2:0);
}
guide::meters(cr,chinese,live);
