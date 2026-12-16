#!/bin/sh
# encode_demo.sh TAKE_DIR FPS: frames.json from record_vscode_demo.cjs -> TAKE_DIR/out.webp and a QA sheet.png
d=$1; fps=$2; cd $d || exit 1
python3 -c "
import json;i=json.load(open('frames.json'));L=['ffconcat version 1.0']
for (n,t),(_,u) in zip(i,i[1:]):L+=[f\"file '{n}'\",f'duration {max(.001,u-t):.4f}']
L.append(f\"file '{i[-2][0]}'\");open('list.txt','w').write('\n'.join(L)+'\n')"
rm -rf png; mkdir png
ffmpeg -loglevel error -f concat -safe 0 -i list.txt -vf "fps=$fps,crop=2160:1800:0:0,scale=1200:-2:flags=lanczos" png/%05d.png
img2webp -loop 0 -lossy -q 78 -m 6 -d $((1000/fps)) png/*.png -o out.webp >/dev/null 2>&1
n=$(ls png | wc -l); step=$(( n/12 + 1 ))
ffmpeg -loglevel error -y -framerate $fps -i png/%05d.png -vf "select='not(mod(n\,$step))',scale=400:-2,tile=4x3" -frames:v 1 sheet.png
echo "$d frames=$n bytes=$(stat -f %z out.webp)"
