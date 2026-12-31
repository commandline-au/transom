/* doctest.qll - Quill's document control under Transom's WebView2 runtime
   (tests/vm/manual/webview-apps.ini, whose disk has it as
   tests/Quill/doctest.qll). A link in the page reaches the script through
   chrome.webview; the script reads the page's text back through
   ExecuteScript; DOC-ZOOM is the zoom (Ctrl+= in the page changes it);
   PRINT opens the print preview. */
window main title='Document test' width=700 height=500;
   document doc fill;
end;

method main_load();
   doc.html = '<div style="background:#2a9d8f;height:2000px;padding:20px"><a href="#ping" style="font:48px sans-serif;color:#ffffff">PING</a> <span>from Quill</span><p><a href="#print" style="font:32px sans-serif;color:#ffffff">PRINT</a></p></div>';
   put 'DOC-SET';
end;

method doc_linkclick(char link);
   if link = 'print' then do;
      put 'DOC-PRINT';
      doc.print();
      return;
   end;
   put ('DOC-LINK ' || link);
   put ('DOC-TEXT ' || doc.text);
   put (catx(' ', 'DOC-ZOOM', doc.zoom));
end;
