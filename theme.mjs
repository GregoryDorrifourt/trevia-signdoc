import {readFileSync} from 'node:fs'

const assets = new Map([
  ['/theme.css','text/css; charset=utf-8'],
  ['/trevia.webp','image/webp']
].map(([path,type])=>[path,{type,data:readFileSync(new URL('.'+path,import.meta.url))}]))

export function serveTheme(req,res){
  const asset=assets.get(req.url)
  if(req.method!=='GET'||!asset)return false
  res.writeHead(200,{'Content-Type':asset.type})
  res.end(asset.data)
  return true
}
