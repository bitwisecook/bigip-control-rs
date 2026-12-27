{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

.. autoclass:: {{ objname }}
   :members: name, reason, get
   :member-order: bysource

Read a target in the view
-------------------------

Generated model link groups return this implementation type for an individual
reference. Read the :attr:`~{{ fullname }}.name` and
:attr:`~{{ fullname }}.reason` on the returned link.

:meth:`~{{ fullname }}.get` is synchronous. It gives the typed target if the
view has that object. If the link cannot supply the target, the method raises
the corresponding link error. For example, a named target with the
``not-loaded`` reason raises :class:`~bigip_control.errors.NotLoadedError`.
The call reads the existing :term:`View` without any new exchange.
Use :meth:`bigip_control.Device.load` with the relation in ``follow`` to get
a new view, then obtain its link.

See :attr:`~bigip_control.model.ltm.ProfileFasthttpLinks.defaults_from` for a
runnable archive example that reads a named parent through a link.
