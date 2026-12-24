"""对发行程序做窗口与离线导出回归。需要 Python 3.11+、psutil、PyMuPDF、Pillow、openpyxl。
示例见 README。原始工程只读，输出目录必须为新目录。
"""
import sys, os, json, subprocess, statistics, hashlib, time, math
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
def check_extra(folder,pages,tasks):
    """按实际输入工程独立核对分区网络。工效回算只使用验收内置的道路清单。"""
    assert [p['stage'] for p in pages]==list(range(50))
    assert all(p['view']=='网络计划图' for p in pages[30:34])
    overview,detail,ranked,full=[p['network'] for p in pages[30:34]]
    groups=[(r.get('group') or '').strip() for r in tasks]
    named=any(groups)
    assert overview['mode']==('overview' if named else 'details')
    assert overview['overview_rows']==overview['zones']==(len(set(groups)) if named else 0)
    assert detail['mode']==ranked['mode']=='single' and full['mode']=='details'
    assert detail['ranked'] is False and ranked==dict(detail,ranked=True)
    assert full['matches']==overview['matches']==len(tasks)
    assert not full['ranked'] and 'cross' not in full
    selected=groups[detail['first_row']]
    assert (selected or not named) and detail['matches']==groups.count(selected)
    assert detail['events']>0 and detail['days'][0]<=detail['days'][1]
    assert detail['levels'][0]<=detail['levels'][1]
    ids={str(r['id']):groups[i] for i,r in enumerate(tasks)}
    links=[(ids[str(e['id'])],groups[i]) for i,r in enumerate(tasks) for e in r.get('predecessors',[])]
    cross=sum((a==selected)!=(b==selected) for a,b in links)
    assert detail['cross']==cross and (cross or all(a==b for a,b in links))
    assert all(0<p['rows']<=detail['matches'] for p in pages[31:33])
    if all('es' in r and 'ef' in r for r in tasks):
        zone=[r for r,g in zip(tasks,groups) if g==selected]
        assert detail['days']==[min(r['es'] for r in zone),max(r['ef'] for r in zone)]
    assert all((p['duration'],p['finish'],p['task_count'])==
               (pages[0]['duration'],pages[0]['finish'],len(tasks)) for p in pages[30:40]+pages[44:])
    assert [p['estimate'] for p in pages[34:37]]==[
        dict(preview=True,resources=opened,results=results)
        for opened,results in [(False,False),(True,False),(True,True)]]
    screens=[folder/f'{i:02d}.png' for i in range(30,40)]
    for image in screens:
        with Image.open(image) as shot:
            assert shot.width>0 and shot.height>0
            shot.verify()
    assert len({digest(f) for f in screens[4:]})==6
    if named:
        assert len({digest(f) for f in screens[:4]})==4
    project=read_json(folder/'无施组工效估算.json')
    rules=project['resourceRules']
    measured=[r for r in project['tasks'] if r.get('quantity')]
    assert len(measured)==len(rules)==7 and len(project['planningControls'])==2
    assert project['deadline']=='2027-04-30'
    assert sum(len(r['source']['boqRows']) for r in measured)==8
    for r in measured:
        src=r['source']
        assert src['estimated'] and src['resourceCalc'] and '估算' in r['durationBasis']
        assert len(src['resourceRules'])==1
        rule=rules[src['resourceRules'][0]]
        assert rule['estimated'] and rule['task']==r['id'] and rule['basis']=='班组日'
        assert rule['unit']==r['unit'] and rule['rate']>0 and '待核' in rule['note']
        uses={item['kind']:item['demand'] for item in r['resources']}
        assert set(uses)=={'班组','人员','机械'} and r['owner']
        assert all(0<item['demand']<=item['limit'] for item in r['resources'])
        capacity=uses['班组']*rule['rate']
        assert math.isclose(r['dailyCapacity'],capacity) and math.isclose(src['resourceCapacity'],capacity)
        assert r['duration']==math.ceil(r['quantity']/capacity)
    imported,leveled,blocked=[page['limits'] for page in pages[37:40]]
    assert imported==dict(expanded=True,caps=4,balance=True)
    assert leveled['open'] and leveled['confirm'] and not leveled['issues']
    assert blocked['open'] and not blocked['confirm'] and any('人员' in t and '4' in t for t in blocked['issues'])
    assert [n for n,date in leveled['peaks']]==[1,6,1]
    assert all(date for n,date in leveled['peaks'])
    assert blocked['peaks'][1][0]>4
    for file,persons in [('限额均衡试排.json',12),('投入超限试排.json',4)]:
        plan=read_json(folder/file)
        assert plan['resourceBalance']
        assert {(r['kind'],r['name']):r['limit'] for r in plan['resourceCaps']}=={
            ('班组',''):2,('人员',''):persons,('机械',''):1,('机械','摊铺机'):1}
        assert sorted(t['duration'] for t in plan['tasks'])==[4,5]
        assert all(t['dailyCapacity']==160 for t in plan['tasks'])
        assert all(sum(r['demand'] for r in t['resources'] if r['kind']=='人员')==6 for t in plan['tasks'])
    resources=check_resources_and_tree(folder,pages,tasks)
    return dict(zones=overview['zones'],tasks=detail['matches'],interfaces=cross,resources=resources,
                estimated=len(measured),peaks=leveled['peaks'],blocked=blocked['issues'])

def check_resources_and_tree(folder,pages,tasks):
    assert [p['appearance'] for p in pages[47:50]]==[
        dict(update=True,reduced=False,offer=False),dict(update=False,reduced=True,offer=False),
        dict(update=False,reduced=False,offer=True)]
    assert len({digest(folder/f'{i:02d}.png') for i in range(46,50)})==4
    for i in range(40,50):
        with Image.open(folder/f'{i:02d}.png') as shot:
            shot.verify()
    assert all(p['view']=='资源计划' for p in pages[40:44])
    assert len({digest(folder/f'{i:02d}.png') for i in range(40,44)})==4
    aggregate,single,table,transfer=[p['resources'] for p in pages[40:44]]
    assert not aggregate['table'] and not single['table']
    assert aggregate['matches']>=single['matches']>0 and aggregate['areas']>0
    assert single['kind']=='机械' and single['name']
    assert table['table'] and table['name']==single['name'] and table['shown']==single['matches']
    assert transfer['table'] and transfer['action']=='转场'
    sample=pages[40]['sample']
    if sample:
        source=read_json(folder/'资源调度样例_时标.json')['tasks']
        assert single['机械']['cap']==3 and single['机械']['peak']==3
        assert transfer['shown']>0 and aggregate['areas']==5
    else:
        source=tasks
    def normalize(name):
        return ''.join(name.split()).replace('＃','#').lower()
    def validate_demand(data,kind,name=''):
        total=0
        change=[0]*(data['days']+1)
        for t in source:
            n=sum(r['demand'] for r in t.get('resources',[]) if r['kind']==kind and
                r.get('name','').strip() and (not name or normalize(r['name'])==normalize(name)))
            total+=n*t['duration']
            if 'es' in t and 'ef' in t:
                change[t['es']]+=n
                change[t['ef']]-=n
        assert total==data[kind]['total'],(kind,name,total,data[kind])
        if all('es' in t and 'ef' in t for t in source):
            for i in range(1,len(change)):
                change[i]+=change[i-1]
            assert (max(change),change.index(max(change)))==(data[kind]['peak'],data[kind]['day'])
    for kind in ['人员','机械','班组']:
        validate_demand(aggregate,kind)
    validate_demand(single,'机械',single['name'])
    assert all(p['view']=='施工横道图' for p in pages[44:47])
    opened,partial,closed=[p['hierarchy'] for p in pages[44:47]]
    if opened is not None:
        paths=[]
        for t in tasks:
            src=t.get('source') or {}
            group=(t.get('group') or '').strip()
            area=(src.get('siteArea') or '').strip()
            building=(src.get('siteBuilding') or '').strip()
            if not area and not building and ' / ' in group:
                area,building=(v.strip() for v in group.split(' / ',1))
            area=area or group
            paths.append((area,'' if area==building else building))
        areas={a for a,b in paths}
        nodes=len(areas)+len({(a,b) for a,b in paths if b})
        assert opened==[nodes+len(tasks),nodes,len(tasks)]
        assert closed==[len(areas),0,0]
        assert closed[0]<=partial[0]<opened[0] and partial[1]<nodes and partial[2]<len(tasks)
    else:
        assert partial is None and closed is None
    return dict(sample=sample,workdays=aggregate['days'],people=aggregate['人员'],machines=aggregate['机械'],
                selected=single['name'],transfers=transfer['shown'],tree=[opened,partial,closed])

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
        work=read_json(out/label/'工效错峰.json')
        r=work['tasks']
        assert len(r)==2 and {x['duration'] for x in r}=={4,5} and all(x['dailyCapacity']==160 for x in r)
        assert r[1]['source']['resourceAfter']==[r[0]['id']] and len(r[0]['resources'])==3
        extra=check_extra(out/label,pages,read_json(args[-1])['tasks'])
        assert len({r['view'] for r in pages[:5]})==5
        assert [r['view'] for r in pages[19:23]]==['网络计划图','施工横道图','进度斜率图','网络计划图']
        boq=read_json(out/label/'归并初排.json')
        assert len(boq['planningControls'])==2,boq.get('planningMilestones')
        assert len(boq['tasks'])==8 and boq['tasks'][0]['quantity']==2100
        assert boq['planningControls'][0]['before']==['A001'] and boq['planningControls'][0]['after']==['A002','A003','A004']
        assert boq['planningControls'][1]['before']==['A005','A006','A007']
        assert all(t['constraintStart']=='2027-02-15' for t in boq['tasks'][1:4])
        assert sum(len(t['source']['boqRows']) for t in boq['tasks'] if not t['id'].startswith("J"))==8
        assert boq['deadline']=='2027-04-30' and all(t['duration']>1 for t in boq['tasks'] if not t['id'].startswith("J"))
        assert all(r['duration']==pages[0]['duration'] for r in pages[19:40]+pages[44:])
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
            stats['network_and_estimate']=extra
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
    assert len(val.sheetnames)==7 and {'区域单体工作面','分级进度计划'}<=set(val.sheetnames)
    outline=val['分级进度计划']
    assert not outline.sheet_properties.outlinePr.summaryBelow
    actual={}
    for i in range(3,outline.max_row+1):
        kind=outline.cell(i,2).value
        if kind in ('工作','里程碑'):
            assert outline.row_dimensions[i].outlineLevel in (1,2)
            actual[outline.cell(i,3).value]=(outline.cell(i,1).value,outline.cell(i,5).value)
        else:
            assert kind in ('施工区域','施工单体')
            assert outline.row_dimensions[i].outlineLevel==int(kind=='施工单体')
    assert actual=={str(r['id']):(r['name'],r['duration']) for r in tasks}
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


