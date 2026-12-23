"""只在选择 OCR 或本地模型时，通过隔离解释器启动。"""
import sys, json, pathlib

def extra_lines(raw, page):
    """对少量短行做第二次识别。只提供复核摘录，不修改主识别的工程量或日期。"""
    import numpy as np
    import pypdfium2
    import schedule_draft
    def runs(mask):
        delta = np.diff(np.r_[False, mask, False].astype(int))
        return list(zip(np.where(delta == 1)[0], np.where(delta == -1)[0]))
    with pypdfium2.PdfDocument(raw) as doc:
        sheet = doc[page]
        try:
            bitmap = sheet.render(scale=min(2., 2200/max(1, *sheet.get_size())))
            try:
                pixels = np.array(bitmap.to_pil().convert("RGB"))[:, :, ::-1].copy()
            finally:
                bitmap.close()
        finally:
            sheet.close()
    ink = pixels.min(2) < 180
    candidates = []
    for top,bottom in runs(ink.any(1)):
        height = bottom - top
        if not (10 <= height <= 140):
            continue
        groups = runs(ink[top:bottom].any(0))
        if len(groups) < 4 or len(groups) > 100:
            continue
        pad = max(2,int(height/10))
        crops = []
        for i,(x,end) in enumerate(groups):
            if i:
                gap = min(x-groups[i-1][1],max(2,height//6))
                crops.append(np.full((height,gap,3),255,dtype=np.uint8))
            crops.append(pixels[top:bottom,x:end])
        line = np.pad(np.concatenate(crops,axis=1),((pad,pad),(pad,pad),(0,0)),constant_values=255)
        result,_ = schedule_draft._ocr_engine(line,use_det=False,use_cls=False)
        if result and len(result)==1:
            _,value,score = result[0]
            if float(score)>=.84 and any(ch.isdigit() for ch in value):
                candidates.append(value)
    return candidates

def scan(data):
    import schedule_draft,base64
    response=schedule_draft.handle('/api/draft/parse',data)[1]
    raw=base64.b64decode(data.get('data',''),validate=True)
    for page in response['pages']:
        if page['mode']!='OCR':
            continue
        i=page['page']
        rows=[row['raw'] for row in response['sources']+response['notes'] if row.get('page')==i]
        if any(ch.isdigit() for row in rows for ch in row) or len(rows)>16:
            continue
        response['warnings'].append(f'第 {i} 页首次识别没有数字，请核对是否漏识日期或工程量。')
        if i>20:
            continue
        try:
            extra=extra_lines(raw,i-1)
        except (ValueError,RuntimeError,TypeError,IndexError):
            continue
        for row,value in enumerate(extra,1):
            if len(response['notes'])>=160:
                break
            # 保持与既有资料引用兼容，不把二次识别值加入 deadlines 或 sources。
            note=schedule_draft.Document(response['name'],raw).evidence(
                '补识别候选，须核对原页：'+value,page=i,ocr=True)
            if not any(n['id']==note['id'] for n in response['notes']):
                response['notes'].append(note)
    return response

kind,src,dst=sys.argv[1:]
data=json.loads(pathlib.Path(src).read_bytes())
try:
    if kind=='schedule':
        import local_model
        response=local_model.generate(data)
    else:
        response=scan(data)
except (ValueError,RuntimeError) as err:
    response={'error':str(err)[:300]}
pathlib.Path(dst).write_text(json.dumps(response,ensure_ascii=False,allow_nan=False),encoding='utf-8')

