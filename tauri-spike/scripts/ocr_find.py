import subprocess, sys, os
target = sys.argv[1]
img = sys.argv[2] if len(sys.argv) > 2 else '/tmp/ui_now2.png'
env = dict(os.environ)
env['LD_LIBRARY_PATH'] = '/tmp/ocr/root/usr/lib/x86_64-linux-gnu'
env['TESSDATA_PREFIX'] = '/tmp/ocr/root/usr/share/tesseract-ocr/5/tessdata'
out = subprocess.run(['/tmp/ocr/root/usr/bin/tesseract', img, 'stdout', '--psm', '6', 'tsv'], capture_output=True, text=True, env=env).stdout
for line in out.splitlines()[1:]:
    f = line.split('\t')
    if len(f) == 12 and f[11].strip():
        print(int(f[6])//2, int(f[7])//2, int(f[8])//2, int(f[9])//2, f[11])
