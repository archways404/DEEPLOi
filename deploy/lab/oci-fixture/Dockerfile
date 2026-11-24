FROM node:24-alpine@sha256:116b800c3754b440ee0aa3ed2f20f5bf3d99a554bfd9adeea09ea8017f6e85f5

USER node
EXPOSE 8080

CMD ["node", "-e", "const secret=process.env.DEPLJ_ACCEPTANCE_SECRET;if(secret)console.log('runtime-secret='+secret);require('http').createServer((request,response)=>{const ready=request.url!=='/not-ready';response.writeHead(ready?200:503,{'content-type':'application/json'});response.end(JSON.stringify({status:ready?'ok':'not-ready',path:request.url}))}).listen(8080,'0.0.0.0')"]
