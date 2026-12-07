"""Imported by the tests that create an AppController: its QSettings (interface preferences) go to
an INI file in a temporary folder of this test process instead of the registry
(HKCU\Software\<organization>). With the registry, two test runs at the same time cleared each
other's values (test_course_detect failed now and then), and a test could touch real keys."""

import atexit
import shutil
import tempfile

from PySide6.QtCore import QSettings

FOLDER = tempfile.mkdtemp(prefix="xxtplus-qsettings-")
QSettings.setDefaultFormat(QSettings.Format.IniFormat)
QSettings.setPath(QSettings.Format.IniFormat, QSettings.Scope.UserScope, FOLDER)
atexit.register(shutil.rmtree, FOLDER, True)
