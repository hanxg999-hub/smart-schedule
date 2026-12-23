"""本项目用便携发行封装。仅收录显式指定的程序、组件、源码与说明，排除用户工程和测试输出。"""
from pathlib import Path
import hashlib,zipfile,shutil,json,tomllib,sys,os

ROOT=Path(__file__).resolve().parent
VERSION=tomllib.loads((ROOT/'Cargo.toml').read_text('utf-8'))['package']['version']
BASE='智能进度计划_'+VERSION
OUT=ROOT.parent/'输出'
DIST=OUT/BASE
CACHE=ROOT.parent/'澜图进度计划_Rust'/'构建环境'
def sha(path):
    with path.open('rb') as fp:return hashlib.file_digest(fp,'sha256').hexdigest()
def licenses():
    notice=DIST/'开源许可'/'Rust组件许可.txt'
    registry=Path(os.environ.get('CARGO_HOME',CACHE/'cargo'))/'registry'/'src'
    home=next(registry.glob("index.crates.io-*"))
    packages=tomllib.loads((ROOT/'Cargo.lock').read_text('utf8'))['package']
    data=['Rust 依赖版本与第三方许可证。以下按本次构建使用的本地依赖缓存收集，包含部分构建期依赖。']
    for pkg in packages:
        name=pkg['name']+'-'+pkg['version']
        folder=home/name
        if not folder.is_dir():continue
        metadata=tomllib.loads((folder/'Cargo.toml').read_text('utf8'))['package']
        data.extend(['','='*72,name,metadata.get('license',''),metadata.get('repository','')])
        files=[f for f in sorted(folder.iterdir()) if f.name.lower().startswith(('license','copying','notice','licence'))]
        if not files and pkg['name']=='atoi_simd':
            data.extend(metadata.get('authors',[]))
            files=[next(home.glob("serde_core-*/LICENSE-APACHE"))]
        for file in files:
            for f in ([file] if file.is_file() else sorted(file.rglob('*'))):
                if f.is_file():data.extend([f.name,f.read_text('utf8',errors='replace')])
    notice.write_text('\n'.join(data),'utf8')
    copy=CACHE/'rust/share/doc/rust/COPYRIGHT-library.html'
    if copy.is_file():shutil.copy2(copy,notice.parent/'Rust标准库许可.html')
def files(dir):
    return [p for p in sorted(dir.rglob('*')) if p.is_file() and not {'工程文件','__pycache__','.git','.codex'}.intersection(p.parts) and p.suffix.lower() not in ('.pyc','.log','.tmp')]
def archive(label,root,folder,paths):
    dst=OUT/(BASE+'_'+label+'.zip')
    assert not dst.exists(),f'已有压缩包 {dst.name}'
    manifest=[]
    with zipfile.ZipFile(dst,'x',compression=zipfile.ZIP_DEFLATED,compresslevel=4,allowZip64=True) as z:
        for path in paths:
            assert path.is_file() and not path.is_symlink()
            rel=path.relative_to(root).as_posix()
            assert not any(n in rel.split('/') for n in ['工程文件','工作草稿','历史备份','__pycache__','target','构建环境'])
            key=folder+'/'+rel
            z.write(path,key,compress_type=zipfile.ZIP_STORED if path.suffix=='.gguf' else zipfile.ZIP_DEFLATED)
            manifest.append(sha(path)+'  '+rel)
        z.writestr(folder+'/'+label+'_SHA256.txt','\n'.join(manifest)+'\n')
    with zipfile.ZipFile(dst) as z:
        assert len(z.namelist())==len(set(z.namelist()))==len(paths)+1
        assert z.testzip() is None
        for line in manifest:
            digest,rel=line.split('  ',1)
            with z.open(folder+'/'+rel) as fp:assert hashlib.file_digest(fp,'sha256').hexdigest()==digest,rel
    result={'文件':dst.name,'条目数':len(paths)+1,'字节':dst.stat().st_size,'SHA256':sha(dst),'CRC及逐项哈希':'通过'}
    print(json.dumps(result,ensure_ascii=False),flush=True)
    return result
if __name__=='__main__':
    assert (DIST/'组件/mpp_bridge.exe').is_file()
    assert (DIST/'离线扩展/离线模型/qwen2.5-1.5b-instruct-q4_k_m.gguf').is_file()
    assert (DIST/'离线扩展/运行环境/python.exe').is_file()
    if any(OUT.glob(BASE+'_*.zip')):sys.exit("同版本已有发行压缩包，请先改用新版本目录。")
    licenses()
    shutil.copy2(ROOT/'使用说明.md',DIST/'使用说明.md')
    core=[DIST/'智能进度计划.exe',DIST/'使用说明.md']+files(DIST/'组件')+files(DIST/'开源许可')
    src=[ROOT/n for n in ['Cargo.toml','Cargo.lock','build.rs','构建.ps1','生成更新包.ps1','使用说明.md','README.md','打包.py','.gitignore']]+files(ROOT/'src')+files(ROOT/'tests')+files(ROOT/'assets')
    checks=[archive('便携版',DIST,BASE,core),archive('源码',ROOT,BASE+'_源码',src),archive('离线扩展',DIST,BASE,files(DIST/'离线扩展'))]
    (OUT/(BASE+'_封装校验.json')).write_text(json.dumps(checks,ensure_ascii=False,indent=2),'utf8')


