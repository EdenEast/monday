// Copies index.html into preview.html, so the viewer works as one file with no server.
const fs=require('node:fs'),{join}=require('node:path')
const app=fs.readFileSync(join(__dirname,'index.html'),'utf8')
const file=join(__dirname,'preview.html'),page=fs.readFileSync(file,'utf8')
const slot=/(<script id="app" type="application\/json">)[\s\S]*?(<\/script>)/
const built=page.replace(slot,(_,open,close)=>open+JSON.stringify(app).replaceAll('<','\\u003c')+close)
if(process.argv[2]==='--check'){
 if(built!==page){console.error('preview.html is out of date. Run build.cjs.');process.exitCode=1}
}else fs.writeFileSync(file,built)
