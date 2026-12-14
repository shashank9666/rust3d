# Reusable Widgets and Layouts

From **Content Drawer → Widget Blueprints → Designer**, expand **Reusable Widgets and Layouts**.

1. Select a widget and enter a name, then click **Save Selected**. To capture every widget in draw order under one name, choose **Save Canvas**.
2. Select an entry from the library and click **Insert Copy** in any project. The widgets keep their appearance, positions, and initial values, and get fresh IDs. If they overlap existing widgets, move the inserted copies in the designer. The insertion is one undoable edit.
3. Use **Export JSON** to transfer a layout to another machine or user; **Import JSON** adds it to the library. Provide an absolute path or browse on Windows. Export will not overwrite an existing file. Names are unique regardless of case.
4. **Remove from Library** removes only the saved preset. It does not affect copies already inserted into scenes.

The library is local to the user account and independent of project saves. A preset is a template for independent editable copies, not a linked instance or nested component. It contains no event graph, actor bindings, files, or runtime state. Wire any copied interactive widgets to the destination project's own Event Graph.
