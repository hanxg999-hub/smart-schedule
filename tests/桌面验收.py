"""对发行程序做窗口与离线导出回归。需要 Python 3.11+、psutil、PyMuPDF、Pillow、openpyxl。
示例见 README。原始工程只读，输出目录必须为新目录。
"""
import sys, os, json, subprocess, statistics, hashlib, time
from pathlib import Path
import psutil,fitz,openpyxl
from PIL import Image
from xml.etree import ElementTree

def read_json(p):
    return json.loads(p.read_text('utf-8-sig'))
def digest(p):
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def command(exe,args):
    env=os.environ.copy()
    env['PATH']=os.pathsep.join([os.path.join(env['WINDIR'],'System32'),env['WINDIR']])
    si=subprocess.STARTUPINFO()
    si.dwFlags|=subprocess.STARTF_USESHOWWINDOW
    si.wShowWindow=subprocess.SW_HIDE
    return subprocess.Popen([str(exe),*map(str,args)],cwd=exe.parent,startupinfo=si,env=env)
def launch(exe,folder,args,observe=False):
    proc=command(exe,[args[0],folder,*args[1:]])
    peak=0; children=set(); ports=set();samples=0; err=''
    if observe:
        w=psutil.Process(proc.pid)
        while proc.poll() is None:
            try:
                peak=max(peak,w.memory_info().rss)
                children.update(c.name() for c in w.children(recursive=True))
                ports.update(c.laddr.port for c in w.net_connections(kind='inet') if c.status=='LISTEN')
                samples+=1
            except psutil.NoSuchProcess:break
            except psutil.AccessDenied:err="权限不足，部分进程信息未读取"
            time.sleep(.05)
    ret=proc.wait(timeout=180)
    assert not ret and (folder/'window.json').is_file(),(folder,ret)
    d=read_json(folder/'window.json')
    if observe:d.update(peak_rss_mib=round(peak/1048576,1),children=list(children),ports=list(ports),samples=samples,error=err)
    return d
def window(exe,out,project):
    synthetic=out/'万项压力.json'
    work=dict(version=2,name='性能测试 · 万项串行计划',start='2026-12-23',calendar={'weekends':True,'holidays':[]},tasks=[dict(name=f"节段施工 {i+1}",id=str(i+1),group=f"{i//2000+1} 工区",duration=1,predecessors=[dict(id=str(i))] if i else []) for i in range(10000)])
    synthetic.write_text(json.dumps(work,ensure_ascii=False),'utf-8')
    first=[];screen=[]
    for n in range(5):
        probe=launch(exe,out/('启动'+str(n+1)),['--probe',project])
        first.append(probe['first_frame_ms']);screen.append(probe['screens'][0]['total_ms'])
    for label,args in [('验收工程',['--inspect',project]),('窄屏',['--inspect','--narrow',project]),('万项',['--stress',synthetic])]:
        d=launch(exe,out/label,args,label=='验收工程')
        pages=d['screens']
        assert len(pages)==17 and len({r['view'] for r in pages[:5]})==5
        count=10000 if label=='万项' else 232
        assert pages[2]['slope']==dict(group='task',mode='auto',available=count,lines=100 if label=='万项' else 16)
        # 验收工程第一项 P01 有 12 天总时差。万项压力工程为串行，首项无时差。
        assert pages[6]['duration']==pages[0]['duration']+int(label=='万项') and pages[7]['finish']==pages[0]['finish']
        assert pages[0]['rows']<25
        if label=='验收工程':
            assert pages[0]['task_count']==232 and pages[0]['duration']==548
            stats={'adapter':d['render'],'exe':digest(exe),'first_app_ms':first,'capture_ms':screen,
                   'first_median_ms':statistics.median(first),'screen_median_ms':statistics.median(screen),
                   'process':{k:d[k] for k in ['peak_rss_mib','children','ports','samples','error']}}
            assert not d['ports'] and not d['children'],stats
        elif label=='万项':
            assert d['benchmarks']['edits']['n']==80 and d['benchmarks']['interval_ms']['n']==180
            stats['10000']=d['benchmarks'];stats['10000']['first_capture_ms']=pages[0]['total_ms']
    return stats
def validate(exe,out,project):
    destination=out/'全格式'
    assert command(exe,['--verify',project,destination]).wait(timeout=120)==0
    result=read_json(destination/'verify.json')
    assert (result['rows'],result['duration'],result['finish'],result['critical'])==(232,548,'2028-06-14',5)
    tasks=read_json(project)['tasks']
    summary={}
    for file in sorted(destination.glob("*.pdf")):
        with fitz.open(file) as pdf:
            texts=[]
            for page in pdf:
                assert abs(page.rect.width-420*72/25.4)<.1 and abs(page.rect.height-297*72/25.4)<.1
                t=page.get_text()
                assert '智能进度计划' in t and '\ufffd' not in t and '澜图' not in t
                assert page.get_fonts() and not page.get_images()
                texts.append(t)
                for word in page.get_text('words'):
                    assert word[0]>=0 and word[1]>=0 and word[2]<=page.rect.width+.1 and word[3]<=page.rect.height+.1
            if file.stem in ['施工横道图','网络计划图','月度计划表']:
                reps=2 if file.stem=='月度计划表' else 1
                for i,r in enumerate(tasks):
                    for j in range(reps):
                        t=texts[i//23*reps+j].replace(' ','').replace('\n','')
                        assert r['name'].replace(' ','') in t,(r['id'],file.name)
                if reps==2:
                    for i in range(0,len(pdf),2):
                        assert '2027-10' in texts[i] and '2027-11' not in texts[i]
                        assert '2027-11' in texts[i+1] and '2028-06' in texts[i+1]
            pdf[0].get_pixmap().save(out/(file.stem+'首幅.png'))
            summary[file.name]=len(pdf)
    assert len(summary)==5
    x=destination/'施工横道图.xlsx'
    form=openpyxl.load_workbook(x);val=openpyxl.load_workbook(x,data_only=True)
    assert len(val.sheetnames)==5
    diff=val['分期工作日'];base=val['计划表']
    for i,r in enumerate(tasks):
        n=i+2;d=r['duration']
        assert base.cell(n,1).value==r['id'] and base.cell(n,3).value==r['name']
        assert form['计划表'].cell(n,11).data_type=='f' and base.cell(n,11).value==base.cell(n,9).value-base.cell(n,7).value
        for k in range(4,diff.max_column+1):
            assert form['分期工作日'].cell(i+6,k).data_type=='f'
            x=max(0,min(base.cell(n,8).value,diff.cell(3,k).value)-max(base.cell(n,7).value,diff.cell(2,k).value))
            if not d:x='◆' if diff.cell(4,k).value<=base.cell(n,5).value<=diff.cell(5,k).value else None
            got=diff.cell(i+6,k).value
            assert (x==got or x is None and got==''),(i,k,x,got)
    num=(diff.max_column-2)*len(tasks)
    png=list(destination.rglob("*.png"));svg=list(destination.rglob("*.svg"))
    assert len(png)==len(svg)==11
    for file in svg:ElementTree.parse(file)
    for file in png:
        with Image.open(file) as im:assert im.width==3840;im.verify()
    assert len(list((destination/'测试工程'/'历史备份').glob('*.json')))==1
    for fmt in ['--calculate','--network']:
        f=out/(fmt+'.json')
        assert command(exe,[fmt,project,f]).wait(timeout=30)==0
        old=digest(f)
        assert command(exe,[fmt,project,f]).wait(timeout=30)!=0 and digest(f)==old
    ref=read_json(out/'--calculate.json')
    assert ref['tasks'][0]['id']=='P01' and ref['tasks'][0]['totalFloat']==12
    for ident in ['P01','M06']:
        modified=read_json(project)
        row=next(t for t in modified['tasks'] if t['id']==ident)
        row['duration']+=1
        temp=out/(ident+'_变更.json');answer=out/(ident+'_重排.json')
        temp.write_text(json.dumps(modified,ensure_ascii=False),'utf8')
        assert command(exe,['--calculate',temp,answer]).wait(timeout=30)==0
        after=read_json(answer)
        assert after['duration']==(548 if ident=='P01' else 549)
        assert after['finish']==('2028-06-14' if ident=='P01' else '2028-06-15')
    net=read_json(out/'--network.json')
    assert len(net['nodes'])==322 and len(net['edges'])==448
    result.update(pdf=summary,formula=num,svg=len(svg),png=len(png))
    return result
if __name__=='__main__':
    exe,out,project=(Path(s).resolve() for s in sys.argv[1:4])
    out.mkdir(parents=True,exist_ok=False)
    old=digest(project)
    stats=window(exe,out,project)
    stats['files']=validate(exe,out,project)
    if len(sys.argv)>4:
        mpp=Path(sys.argv[4]).resolve();h=digest(mpp)
        assert command(exe,['--verify',mpp,out/'MPP']).wait(timeout=180)==0
        m=read_json(out/'MPP'/'verify.json')
        assert m['rows']==59 and m['summary']==24 and h==digest(mpp)
        stats['MPP']=m
    assert old==digest(project)
    (out/'验收数据.json').write_text(json.dumps(stats,ensure_ascii=False,indent=2),'utf8')
    print(json.dumps(stats,ensure_ascii=False,indent=2))


