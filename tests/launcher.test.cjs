// Tests of the npm launcher with the native binary replaced by a stub.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const {join}=require('node:path');
const {spawnSync}=require('node:child_process');

test('the launcher does not exit 0 when a signal that Node survives ended the native binary',()=>{
 // Node ignores or handles some signals (SIGUSR1 starts the debugger), so passing the signal on is not enough.
 const preload=`import cp from 'node:child_process';import {syncBuiltinESMExports} from 'node:module';
cp.spawnSync=()=>({status:null,signal:'SIGUSR1'});process.kill=()=>true;syncBuiltinESMExports();`;
 const run=spawnSync(process.execPath,['--import','data:text/javascript,'+encodeURIComponent(preload),join(__dirname,'../bin/doxguard.js')],{env:{...process.env,DOXGUARD_BINARY_PATH:'synthetic-binary'}});
 assert.equal(run.status,2,String(run.stderr));
});
