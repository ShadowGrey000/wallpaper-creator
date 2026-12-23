const fs=require('node:fs'),assert=require('node:assert/strict');
// Run after cargo build --release with Node.js and FFmpeg on PATH.
const path = require('node:path');
const child = require('node:child_process');
const root = path.resolve(__dirname, '..');
const binary = path.join(root,'target','release','wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(root,'target','quotes-test-'));
const kit = path.join(temp,'kit');
const library = path.join(kit,'quotes.json');
const invoke = (...args) => child.execFileSync(binary, args, {
    env:{...process.env, WALLPAPER_CREATOR_KIT:kit}, windowsHide:true
});
try {
    fs.cpSync(path.resolve(root,'..','presets','control-resonant-1'),kit,{recursive:true});
    const jsonFile = path.join(temp,'test.json');
    const textFile = path.join(temp,'test.txt');
    fs.writeFileSync(jsonFile,JSON.stringify([{en:'First test \u2014 quote',ar:'\u0623\u062d\u0628 \u0627\u0644\u0635\u0628\u0627\u062d',category:'love',author:'Example'}]));
    fs.writeFileSync(textFile,'Offline test sentence\nOffline test sentence\n";throw Error(123);//\n');
    invoke('--import-quotes',kit,jsonFile);
    invoke('--import-quotes',kit,textFile);
    const previous = fs.readFileSync(library);
    invoke('--import-quotes',kit,textFile);
    assert.deepEqual(fs.readFileSync(library),previous);
    fs.writeFileSync(jsonFile,'[{"quote":"bogus","category":"unknown"}]');
    assert.throws(()=>invoke('--import-quotes',kit,jsonFile));
    assert.deepEqual(fs.readFileSync(library),previous);
    const clip = path.join(temp,'sample.mp4');
    child.execFileSync('ffmpeg',['-v','error','-f','lavfi','-i','testsrc2=s=320x180:r=30:d=0.5',clip],{windowsHide:true});
    const preset = path.join(kit,'preset.json');
    invoke('--build',clip,temp,preset,preset);
    const folder = path.join(temp,'sample');
    assert.ok(fs.statSync(path.join(folder,'QUOTE-CREDITS.txt')).size>5000);
    const out=path.join(temp,'saved');
    invoke('--save-preset',path.join(folder,'project.json'),out,'test');
    assert.deepEqual(fs.readFileSync(path.join(out,'test','quotes.json')),previous);
    checkScript(folder);
} finally {
    fs.rmSync(temp,{recursive:true,force:true});
}

function checkScript(folder) {
    const scene=JSON.parse(fs.readFileSync(folder+'/scene.json'));
    const props=JSON.parse(fs.readFileSync(folder+'/project.json')).general.properties;
    const script=scene.objects.find(l=>l.name.endsWith('Custom title')).text.script;
    const engine={runtime:0,userProperties:Object.fromEntries(Object.entries(props).map(([k,v])=>[k,v.value]))};
    const shared={};
    const run=new Function('engine','shared',script.replaceAll('export function ','function ')+'\nreturn {init,update,applyUserProperties,cursorDown,cursorUp,cursorClick}')(engine,shared);
    const action=a=>{shared.resonantKitQuoteAction=a;return run.update()};
    const apply=o=>{run.applyUserProperties(Object.fromEntries(Object.entries(o).map(([k,v])=>['resonant_quote_'+k,v])));return run.update();};
    const title=run.init();
    assert.equal(title,props.resonant_title_text.value);
    const event={worldPosition:{x:1,y:2}};run.cursorDown(event);run.cursorUp(event);run.cursorClick();
    assert.notEqual(run.update(),title);assert.equal(action('original'),title);
    const first=apply({auto:true,interval:10,source:'original',category:'dark'});
    engine.runtime=9;assert.equal(run.update(),first);
    engine.runtime=10;assert.notEqual(run.update(),first);
    assert.equal(action('original'),title);engine.runtime=19;assert.equal(run.update(),title);
    engine.runtime=20;assert.notEqual(run.update(),title);
    const paired=apply({source:'bilingual',category:'all',language:'english'});
    assert.match(action('arabic'),/[\u0600-\u06ff]/);assert.equal(action('english'),paired);
    assert.equal(apply({source:'imported',category:'love',author:true}),'First test — quote  — Example');
    assert.equal(action('arabic'),'أحب الصباح  — Example');
    assert.equal(apply({category:'nature'}),title);
    const all=apply({source:'all',category:'all',language:'english',author:false});
    const found=new Set([all]);
    const expected=JSON.parse(fs.readFileSync(library)).filter(q=>q.en).length;
    let last=all;
    for(let i=1;i<expected;i++){last=action('next');found.add(last);}
    assert.equal(found.size,expected);
    assert.notEqual(action('next'),last);
    console.log('Click, restore, scheduled changes, translations, author, filter and '+found.size+' unique quotes OK');
}
