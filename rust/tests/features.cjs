// From rust/: node tests/features.cjs after cargo build --release
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const run=require('node:child_process').execFileSync;
const root=path.resolve(__dirname,'..'),kit=path.resolve(root,'../presets/control-resonant-1');
const temp=fs.mkdtempSync(path.join(root,'target','feature-test-'));
const read=file=>JSON.parse(fs.readFileSync(file,'utf8'));
const write=(file,data)=>fs.writeFileSync(file,JSON.stringify(data));
const opts={windowsHide:true,env:{...process.env,WALLPAPER_CREATOR_KIT:kit},encoding:'utf8'};
function cli(...args){return run(path.join(root,'target/release/wallpaper-creator.exe'),args,opts).trim();}
try{
    const old=path.join(temp,'old');
    fs.cpSync(kit,old,{recursive:true});
    fs.unlinkSync(path.join(old, 'modules.json'));
    const oldSettings=path.join(old,'settings.json');
    const data=read(oldSettings);
    delete data.quoteLibrary;
    for(const k of Object.keys(data.properties)){
        if(k.startsWith('resonant_audio_') || k.startsWith('resonant_quote_auto') || /^resonant_(glitch|scanline|vignette)_enabled$/.test(k))delete data.properties[k];
    }
    data.layers=data.layers.filter(x=>!x.sound && x.name!=="Calendar heading");
    const grading=data.layers.find(x=>x.name.startsWith('Scene grading,'));
    grading.name='Scene grading, vignette and scanlines';
    data.layers.find(l=>l.name==='Custom title').text.script='export function init(){return "old";}';
    write(oldSettings,data);
    const clip=path.join(temp,'input.mp4');
    run('ffmpeg',['-v','error','-f','lavfi','-i','testsrc2=s=320x180:r=30:d=1','-f','lavfi','-i','sine=frequency=400:duration=1','-c:a','aac',clip],opts);
    for(const audio of ['auto','mute']){
        const cfg=path.join(temp,'config.json');
        write(cfg,{video:{title:audio,audio}});
        const meta=cli('--build',clip,temp,cfg,old);
        const dir=path.dirname(meta),scene=path.join(dir,'scene.json');
        const m=read(meta),s=read(scene);
        m.workshopid='12345';
        const props=m.general.properties;
        props.resonant_glitch_strength.value=0.66;
        props.resonant_vignette_strength.value=0;
        props.resonant_title_text.value='My custom title';
        props.my_extra={value:true,type:'bool',text:'My extra',order:20,index:10};
        const extra={id:2,name:'Custom layer',visible:true,text:'untouched'};
        // Use an unallocated ID near the existing kit IDs.
        extra.id=Math.max(...s.objects.map(item=>item.id))+1;
        s.objects.splice(3,0,extra);
        write(meta,m); write(scene,s);
        const shader=path.join(dir,'shaders/resonant_kit/effects/resonant_finish.frag');
        fs.writeFileSync(shader,'old shader');
        const video=path.join(dir,'materials/wallpaper_video.mp4');
        const bytes=fs.readFileSync(video);
        const backup=cli('--update-features',meta,kit);
        assert.deepEqual(read(path.join(backup,'project.json')),m);
        assert.deepEqual(read(path.join(backup,'scene.json')),s);
        assert.equal(fs.readFileSync(path.join(backup,path.relative(dir,shader)),'utf8'),'old shader');
        const up=read(meta),values=up.general.properties;
        assert.equal(up.workshopid,'12345');
        assert.equal(values.resonant_glitch_enabled.value,true);
        assert.equal(values.resonant_glitch_strength.value,0.66);
        assert.equal(values.resonant_vignette_enabled.value,false);
        assert.ok(values.resonant_vignette_strength.value>0);
        assert.equal(values.resonant_scanline_enabled.value,true);
        assert.equal(values.resonant_title_text.value,'My custom title');
        assert.deepEqual(values.my_extra,props.my_extra);
        assert.ok(values.resonant_quote_auto);
        assert.deepEqual(fs.readFileSync(video),bytes);
        const layers=read(scene).objects;
        assert.deepEqual(layers[3],extra);
        assert.deepEqual(layers[0],s.objects[0]);
        const ids=layers.map(l=>l.id);
        assert.equal(new Set(ids).size,ids.length);
        const card=layers.findIndex(l=>l.name.endsWith('Calendar card'));
        assert.ok(layers[card+1].name.endsWith('Calendar heading'));
        const music = layers.filter(x=>x.sound?.[0]==='sounds/resonant_kit/wallpaper_audio.flac');
        assert.equal(music.length,audio==='auto'?1:0);
        if(audio==='auto')assert.ok(fs.existsSync(path.join(dir,music[0].sound[0])));
        const layer=layers.find(l=>l.name.includes('Scene grading'));
        const engine={userProperties:Object.fromEntries(Object.entries(values).map(([k,v])=>[k,v.value]))};
        const binding=script=>new Function('engine',script.replaceAll('export function','function')+'\nreturn {init,applyUserProperties,update}')(engine);
        for(const [effect,field] of [['glitch','glitchstrength'],['vignette','vignette'],['scanline','scanlines']]){
            const control=binding(layer.effects[0].passes[0].constantshadervalues[field].script);
            const toggle='resonant_'+effect+'_enabled',strength='resonant_'+effect+'_strength';
            assert.equal(control.init(),values[toggle].value?values[strength].value:0);
            control.applyUserProperties({[toggle]:false});assert.equal(control.update(),0);
            control.applyUserProperties({[toggle]:true});assert.equal(control.update(),values[strength].value);
        }
        assert.equal(cli('--update-features',meta,kit),'Already current');
        assert.equal(read(scene).objects.length,layers.length);
        assert.deepEqual(read(meta),up);
        console.log(audio,'upgrade, backup, preservation, effect controls, second update OK');
    }
}finally{fs.rmSync(temp,{recursive:true,force:true});}
